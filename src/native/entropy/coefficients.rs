//! DC, LP, HP, and flexbits coefficient parsing primitives.

use super::adaptive::{
    AcVlcState, AdaptiveVlc, DcVlcState, observe_abs_level, observe_first_index, observe_index,
};
use super::bit_reader::BitWindow;
use super::vlc::{self, PrefixTable};
use super::{AdaptiveHpScan, AdaptiveLpScan, EntropyError, HpScanDirection, PacketBitReader};

pub(super) const ABS_REMAP: [i32; 6] = [2, 3, 4, 6, 10, 14];
pub(super) const ABS_FIXED_LENGTH: [u8; 6] = [0, 0, 1, 2, 2, 2];
pub(super) const RUN_REMAP: [u8; 15] = [1, 2, 3, 5, 7, 1, 2, 3, 5, 7, 1, 2, 3, 4, 5];
pub(super) const RUN_BIN: [i8; 15] = [-1, -1, -1, -1, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0];
pub(super) const RUN_FIXED_LENGTH: [u8; 15] = [0, 0, 1, 1, 3, 0, 0, 1, 1, 2, 0, 0, 0, 0, 1];

/// `(run << 3) | length` for every eight-bit prefix, indexed by maximum run.
///
/// A run code and its refinement span at most seven bits, so one peeked byte
/// resolves every run of maximum one through fourteen. Each entry depends only
/// on its first `length` bits because the codes are prefix-free.
static RUN_LOOKUP: [[u8; 256]; 15] = run_lookup();

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "const evaluation; prefixes are below 256 and the used RUN_BIN entries are non-negative"
)]
const fn run_lookup() -> [[u8; 256]; 15] {
    let small = [
        PrefixTable::new(vlc::RUN_VALUE_CODES[0]),
        PrefixTable::new(vlc::RUN_VALUE_CODES[1]),
        PrefixTable::new(vlc::RUN_VALUE_CODES[2]),
    ];
    let index = PrefixTable::new(vlc::RUN_INDEX_CODES);
    let mut table = [[0_u8; 256]; 15];
    let mut max_run = 1;
    while max_run < 15 {
        let mut prefix = 0;
        while prefix < 256 {
            let byte = prefix as u8;
            let (run, length) = if max_run == 1 {
                (1, 0)
            } else if max_run < 5 {
                let [length, run] = small[max_run - 2].entry(byte).to_be_bytes();
                assert!(length != 0, "RUN_VALUE codes are complete");
                (run, length)
            } else {
                let [code_length, run_index] = index.entry(byte).to_be_bytes();
                assert!(code_length != 0, "RUN_INDEX codes are complete");
                let table_index = run_index as usize + 5 * RUN_BIN[max_run] as usize;
                let fixed = RUN_FIXED_LENGTH[table_index];
                let refinement = ((prefix << code_length) & 0xff) >> (8 - fixed);
                (
                    RUN_REMAP[table_index] + refinement as u8,
                    code_length + fixed,
                )
            };
            assert!(run <= 15 && length <= 7, "run entry packs into one byte");
            table[max_run][prefix] = (run << 3) | length;
            prefix += 1;
        }
        max_run += 1;
    }
    table
}

/// A JPEG XR frequency band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrequencyBand {
    /// DC coefficients.
    Dc = 0,
    /// Lowpass coefficients.
    Lowpass = 1,
    /// Highpass coefficients.
    Highpass = 2,
}

/// Whether a syntax element uses luma or chroma adaptive state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentClass {
    /// The first component in an image plane.
    Luma,
    /// Any component after the first.
    Chroma,
}

impl ComponentClass {
    /// The class of component `component` of an image plane: luma for the
    /// first and chroma for every other, whatever the component represents.
    pub(crate) const fn of(component: usize) -> Self {
        if component == 0 {
            Self::Luma
        } else {
            Self::Chroma
        }
    }

    pub(super) const fn is_chroma(self) -> bool {
        matches!(self, Self::Chroma)
    }
}

/// One run/level pair in codestream order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunLevel {
    /// Number of zero coefficients before this coefficient.
    pub run: u8,
    /// Signed, non-zero VLC-coded coefficient part.
    pub level: i32,
}

/// The non-zero coefficients decoded from one 4-by-4 block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedBlock {
    entries: [RunLevel; 15],
    len: u8,
    start_location: u8,
}

impl DecodedBlock {
    /// Returns run/level pairs in codestream order.
    #[must_use]
    pub fn entries(&self) -> &[RunLevel] {
        &self.entries[..usize::from(self.len)]
    }

    /// Returns the number of non-zero coefficients.
    #[must_use]
    pub const fn non_zero_count(&self) -> u8 {
        self.len
    }
}

/// Decodes one DC coefficient as specified by T.832 Table 49.
pub fn decode_dc_coefficient(
    reader: &mut PacketBitReader<'_>,
    model_bits: u8,
    has_abs_level: bool,
    class: ComponentClass,
    state: &mut DcVlcState,
) -> Result<i32, EntropyError> {
    if model_bits > 15 {
        return Err(EntropyError::InvalidParameter {
            parameter: "DC model bits",
            value: i64::from(model_bits),
        });
    }
    let mut coefficient = if has_abs_level {
        decode_abs_level(reader, state.abs_level(class.is_chroma()))?
            .checked_sub(1)
            .ok_or(EntropyError::CoefficientOverflow)?
    } else {
        0
    };
    if model_bits != 0 {
        let refinement = i32::try_from(reader.read_bits(model_bits)?)
            .map_err(|_| EntropyError::CoefficientOverflow)?;
        coefficient = coefficient
            .checked_shl(u32::from(model_bits))
            .and_then(|value| value.checked_add(refinement))
            .ok_or(EntropyError::CoefficientOverflow)?;
    }
    apply_sign(reader, coefficient)
}

/// Decodes the run/level representation of one LP or HP 4-by-4 block.
pub fn decode_ac_block(
    reader: &mut PacketBitReader<'_>,
    band: FrequencyBand,
    class: ComponentClass,
    start_location: u8,
    state: &mut AcVlcState,
) -> Result<DecodedBlock, EntropyError> {
    let mut output = DecodedBlock {
        entries: [RunLevel::default(); 15],
        len: 0,
        start_location,
    };
    decode_ac_coefficients(
        reader,
        band,
        class,
        start_location,
        state,
        |run, _, level| output.push(run, level),
    )?;
    Ok(output)
}

/// Decodes HP coefficients directly into their adaptive scan destinations.
///
/// On error, the caller must discard the partial output and scan state along
/// with the failed tile. The public run/level decoder retains its original
/// behavior and does not modify a scan until the entire block has decoded.
///
/// Kept out of line: the one plane reader that calls it reads faster
/// calling it than with it inlined into its block loop.
#[inline(never)]
pub(crate) fn decode_hp_block(
    reader: &mut PacketBitReader<'_>,
    class: ComponentClass,
    state: &mut AcVlcState,
    scan: &mut AdaptiveHpScan,
    direction: HpScanDirection,
    output: &mut [i32; 16],
) -> Result<u8, EntropyError> {
    decode_ac_coefficients(
        reader,
        FrequencyBand::Highpass,
        class,
        1,
        state,
        |_, index, level| scan.place(direction, output, index, level),
    )
}

/// [`decode_hp_block`] for the blocks of one component macroblock whose bits
/// `coded` sets, the `n`th of them `blocks[order[n]]`, one window over all of
/// them: each block's high-pass positions are cleared, then decoded. Returns
/// the coefficients decoded, or `None`, having read and changed nothing,
/// where the packet may end first.
#[inline(never)]
pub(crate) fn decode_hp_blocks(
    reader: &mut PacketBitReader<'_>,
    class: ComponentClass,
    state: &mut AcVlcState,
    scan: &mut AdaptiveHpScan,
    direction: HpScanDirection,
    blocks: &mut [[i32; 16]; 16],
    order: &[usize],
    coded: u16,
) -> Option<Result<i32, EntropyError>> {
    let chroma = class.is_chroma();
    let mut window = reader.window_of(coded.count_ones() as usize * MAX_BLOCK_BITS)?;
    let mut coded = u32::from(coded);
    let mut count = 0;
    let scan = scan.selected(direction);
    while coded != 0 {
        let nth = coded.trailing_zeros() as usize;
        coded &= coded - 1;
        let output = &mut blocks[order[nth] & 15];
        *output = [0; 16];
        let decoded = ac_block(&mut window, chroma, 1, state, |_, index, level| {
            scan.put(output, index, level);
            Ok(())
        });
        match decoded {
            Ok(non_zero) => count += i32::from(non_zero),
            Err(error) => {
                reader.resume(&window);
                return Some(Err(error));
            }
        }
    }
    reader.resume(&window);
    Some(Ok(count))
}

/// Decodes LP coefficients directly into their adaptive scan destinations.
///
/// Placement order and results match [`decode_ac_block`] with each entry
/// placed through the scan in turn. As with [`decode_hp_block`], the caller
/// must discard the partial output and scan state on error.
pub(crate) fn decode_lp_block(
    reader: &mut PacketBitReader<'_>,
    class: ComponentClass,
    start_location: u8,
    state: &mut AcVlcState,
    scan: &mut AdaptiveLpScan,
    output: &mut [i32; 16],
) -> Result<u8, EntropyError> {
    decode_ac_coefficients(
        reader,
        FrequencyBand::Lowpass,
        class,
        start_location,
        state,
        |_, index, level| scan.place(output, index, level),
    )
}

/// Bits no block's syntax exceeds: fifteen coefficients of at most a
/// seven-bit index, a sign, a six-bit level index, a 38-bit escaped level and
/// a seven-bit run.
const MAX_BLOCK_BITS: usize = 15 * 64;

#[inline]
fn decode_ac_coefficients(
    reader: &mut PacketBitReader<'_>,
    band: FrequencyBand,
    class: ComponentClass,
    start_location: u8,
    state: &mut AcVlcState,
    emit: impl FnMut(u8, u8, i32) -> Result<(), EntropyError>,
) -> Result<u8, EntropyError> {
    if band == FrequencyBand::Dc {
        return Err(EntropyError::InvalidParameter {
            parameter: "AC frequency band",
            value: i64::from(band as u8),
        });
    }
    if !(1..=15).contains(&start_location) {
        return Err(EntropyError::InvalidParameter {
            parameter: "block start location",
            value: i64::from(start_location),
        });
    }
    // A block that cannot reach the packet end is read without checking for
    // it; near the end, each read checks, as the serial syntax does.
    let chroma = class.is_chroma();
    match reader.window_of(MAX_BLOCK_BITS) {
        Some(mut window) => {
            let result = ac_block(&mut window, chroma, start_location, state, emit);
            reader.resume(&window);
            result
        }
        None => checked_block(reader, chroma, start_location, state, emit),
    }
}

/// [`ac_block`] for a block that may reach the packet end, out of the way of
/// the loop that cannot.
#[inline(never)]
fn checked_block(
    reader: &mut PacketBitReader<'_>,
    chroma: bool,
    start_location: u8,
    state: &mut AcVlcState,
    emit: impl FnMut(u8, u8, i32) -> Result<(), EntropyError>,
) -> Result<u8, EntropyError> {
    ac_block(reader, chroma, start_location, state, emit)
}

/// The syntax elements of an AC block, read with a check of the packet end
/// each ([`PacketBitReader`]) or from a window that cannot reach it
/// ([`BitWindow`]).
trait BlockSource {
    /// Called before each coefficient, which takes at most 57 bits but for an
    /// escaped level.
    fn refill(&mut self);
    fn symbol(&mut self, syntax: &'static str, table: &PrefixTable) -> Result<u8, EntropyError>;
    fn sign(&mut self) -> Result<bool, EntropyError>;
    /// A run of at most `max_run` when one is coded, else zero.
    fn run_if(&mut self, coded: bool, max_run: u8) -> Result<u8, EntropyError>;
    fn level(&mut self, state: &mut AdaptiveVlc) -> Result<i32, EntropyError>;
}

impl BlockSource for PacketBitReader<'_> {
    fn refill(&mut self) {}

    fn symbol(&mut self, syntax: &'static str, table: &PrefixTable) -> Result<u8, EntropyError> {
        vlc::decode(self, syntax, table)
    }

    fn sign(&mut self) -> Result<bool, EntropyError> {
        self.read_bit()
    }

    fn run_if(&mut self, coded: bool, max_run: u8) -> Result<u8, EntropyError> {
        if coded {
            decode_run_cached(self, max_run)
        } else {
            Ok(0)
        }
    }

    fn level(&mut self, state: &mut AdaptiveVlc) -> Result<i32, EntropyError> {
        decode_abs_level(self, state)
    }
}

impl BlockSource for BitWindow<'_> {
    #[inline(always)]
    fn refill(&mut self) {
        Self::refill(self);
    }

    #[inline(always)]
    fn symbol(&mut self, syntax: &'static str, table: &PrefixTable) -> Result<u8, EntropyError> {
        let [length, symbol] = table.entry(self.word().to_be_bytes()[0]).to_be_bytes();
        if length == 0 {
            return Err(EntropyError::InvalidVlc {
                syntax,
                bit_position: self.position(),
            });
        }
        self.skip(u32::from(length));
        Ok(symbol)
    }

    #[inline(always)]
    fn sign(&mut self) -> Result<bool, EntropyError> {
        Ok(self.take(1) != 0)
    }

    #[inline(always)]
    fn run_if(&mut self, coded: bool, max_run: u8) -> Result<u8, EntropyError> {
        // Whether a run is coded is data: the entry is masked, not branched
        // around.
        let row = RUN_LOOKUP.get(usize::from(max_run));
        match row {
            Some(row) if max_run != 0 || !coded => {
                let mask = u8::from(coded).wrapping_neg();
                let entry = row[usize::from(self.word().to_be_bytes()[0])] & mask;
                self.skip(u32::from(entry & 7));
                Ok(entry >> 3)
            }
            _ => Err(invalid_max_run(max_run)),
        }
    }

    #[inline(always)]
    fn level(&mut self, state: &mut AdaptiveVlc) -> Result<i32, EntropyError> {
        let index = self.symbol("ABS_LEVEL_INDEX", &vlc::ABS_LEVEL[state.table_index()])?;
        observe_abs_level(state, index);
        match (
            ABS_FIXED_LENGTH.get(usize::from(index)),
            ABS_REMAP.get(usize::from(index)),
        ) {
            // at most two bits
            (Some(&fixed), Some(&base)) => {
                Ok(base + (self.take(u32::from(fixed)) as u32).cast_signed())
            }
            _ => {
                let (level, window) = escaped_level(*self);
                *self = window;
                Ok(level)
            }
        }
    }
}

/// The level of an escaped `ABS_LEVEL_INDEX`: at most 38 bits and a level
/// of at most 2^30 + 1. Takes the window by value, so that the caller's stays in
/// registers.
#[cold]
#[inline(never)]
fn escaped_level(mut window: BitWindow<'_>) -> (i32, BitWindow<'_>) {
    window.refill();
    let mut fixed = window.take(4) as u32 + 4;
    if fixed == 19 {
        fixed += window.take(2) as u32;
        if fixed == 22 {
            fixed += window.take(3) as u32;
        }
    }
    // at most 29 bits, after at most 9
    let level = (1 << fixed) + 2 + (window.take(fixed) as u32).cast_signed();
    window.refill();
    (level, window)
}

#[inline(always)]
fn ac_block<S: BlockSource>(
    source: &mut S,
    chroma: bool,
    start_location: u8,
    state: &mut AcVlcState,
    mut emit: impl FnMut(u8, u8, i32) -> Result<(), EntropyError>,
) -> Result<u8, EntropyError> {
    // A level is the last symbol of a coefficient but for the first, whose
    // run follows it.
    source.refill();
    let first = {
        let state = state.first_index(chroma);
        let symbol = source.symbol("FIRST_INDEX", &vlc::FIRST_INDEX[state.table_index()])?;
        observe_first_index(state, symbol);
        symbol
    };
    let sign = source.sign()?;
    let mut successors = first >> 2;
    let mut context = (first & 1 != 0) && (successors & 1 != 0);
    let mut location = start_location;
    let mut non_zero = 0;

    let magnitude = if first & 2 != 0 {
        source.level(state.abs_level(context))?
    } else {
        1
    };
    let run = source.run_if(first & 1 == 0, 15 - location)?;
    location = advance_location(location, run)?;
    emit(run, location - 1, with_sign(magnitude, sign))?;
    non_zero += 1;

    while successors != 0 {
        source.refill();
        let run = source.run_if(successors & 1 == 0, 15_u8.saturating_sub(location))?;
        location = advance_location(location, run)?;
        let index = match location.cmp(&15) {
            core::cmp::Ordering::Less => {
                let state = state.index(chroma, context);
                let symbol = source.symbol("INDEX_A", &vlc::INDEX_A[state.table_index()])?;
                observe_index(state, symbol);
                symbol
            }
            core::cmp::Ordering::Equal => source.symbol("INDEX_B", &vlc::INDEX_B)?,
            core::cmp::Ordering::Greater => u8::from(source.sign()?),
        };
        successors = index >> 1;
        context = context && (successors & 1 != 0);
        let sign = source.sign()?;
        let magnitude = if index & 1 != 0 {
            source.level(state.abs_level(context))?
        } else {
            1
        };
        emit(run, location - 1, with_sign(magnitude, sign))?;
        non_zero += 1;
    }
    Ok(non_zero)
}

impl DecodedBlock {
    fn push(&mut self, run: u8, level: i32) -> Result<(), EntropyError> {
        let Some(slot) = self.entries.get_mut(usize::from(self.len)) else {
            return Err(EntropyError::InvalidParameter {
                parameter: "non-zero coefficients in block",
                value: i64::from(self.len) + 1,
            });
        };
        *slot = RunLevel { run, level };
        self.len += 1;
        Ok(())
    }
}

#[inline]
fn advance_location(location: u8, run: u8) -> Result<u8, EntropyError> {
    let next = location
        .checked_add(run)
        .and_then(|value| value.checked_add(1))
        .ok_or(EntropyError::InvalidParameter {
            parameter: "coefficient location",
            value: i64::from(location) + i64::from(run) + 1,
        })?;
    if next > 16 {
        return Err(EntropyError::InvalidParameter {
            parameter: "coefficient location",
            value: i64::from(next),
        });
    }
    Ok(next)
}

#[expect(
    clippy::inline_always,
    reason = "a call per symbol made HP and LP block decoding up to 12% slower"
)]
#[inline(always)]
fn decode_abs_level(
    reader: &mut PacketBitReader<'_>,
    state: &mut AdaptiveVlc,
) -> Result<i32, EntropyError> {
    let index = vlc::decode(
        reader,
        "ABS_LEVEL_INDEX",
        &vlc::ABS_LEVEL[state.table_index()],
    )?;
    observe_abs_level(state, index);
    if index < 6 {
        let fixed = ABS_FIXED_LENGTH[usize::from(index)];
        let refinement = i32::try_from(reader.read_bits(fixed)?)
            .map_err(|_| EntropyError::CoefficientOverflow)?;
        return ABS_REMAP[usize::from(index)]
            .checked_add(refinement)
            .ok_or(EntropyError::CoefficientOverflow);
    }

    let mut fixed =
        u8::try_from(reader.read_bits(4)?).map_err(|_| EntropyError::CoefficientOverflow)? + 4;
    if fixed == 19 {
        fixed +=
            u8::try_from(reader.read_bits(2)?).map_err(|_| EntropyError::CoefficientOverflow)?;
        if fixed == 22 {
            fixed += u8::try_from(reader.read_bits(3)?)
                .map_err(|_| EntropyError::CoefficientOverflow)?;
        }
    }
    let refinement =
        i32::try_from(reader.read_bits(fixed)?).map_err(|_| EntropyError::CoefficientOverflow)?;
    (1_i32.checked_shl(u32::from(fixed)))
        .and_then(|base| base.checked_add(2))
        .and_then(|base| base.checked_add(refinement))
        .ok_or(EntropyError::CoefficientOverflow)
}

/// [`decode_run`] through [`RUN_LOOKUP`], falling back near the packet end.
#[expect(
    clippy::inline_always,
    reason = "a call per symbol made HP and LP block decoding up to 12% slower"
)]
#[inline(always)]
fn decode_run_cached(reader: &mut PacketBitReader<'_>, max_run: u8) -> Result<u8, EntropyError> {
    if let Some(row) = RUN_LOOKUP
        .get(usize::from(max_run))
        .filter(|_| max_run != 0)
    {
        let entry = row[usize::from(reader.peek_byte())];
        if reader.skip_cached(entry & 7) {
            return Ok(entry >> 3);
        }
    }
    decode_run(reader, max_run)
}

#[cold]
fn invalid_max_run(max_run: u8) -> EntropyError {
    EntropyError::InvalidParameter {
        parameter: "maximum coefficient run",
        value: i64::from(max_run),
    }
}

#[cold]
#[inline(never)]
fn decode_run(reader: &mut PacketBitReader<'_>, max_run: u8) -> Result<u8, EntropyError> {
    if max_run == 0 || max_run > 14 {
        return Err(invalid_max_run(max_run));
    }
    if max_run < 5 {
        return match max_run {
            2 => vlc::decode(reader, "RUN_VALUE", &vlc::RUN_VALUE_2),
            3 => vlc::decode(reader, "RUN_VALUE", &vlc::RUN_VALUE_3),
            4 => vlc::decode(reader, "RUN_VALUE", &vlc::RUN_VALUE_4),
            // one, the only other run below five that the check above admits
            _ => Ok(1),
        };
    }

    let run_index = vlc::decode(reader, "RUN_INDEX", &vlc::RUN_INDEX)?;
    let table_index = i16::from(run_index) + 5 * i16::from(RUN_BIN[usize::from(max_run)]);
    let table_index = usize::try_from(table_index).map_err(|_| EntropyError::InvalidParameter {
        parameter: "run table index",
        value: i64::from(table_index),
    })?;
    let fixed = RUN_FIXED_LENGTH[table_index];
    let refinement =
        u8::try_from(reader.read_bits(fixed)?).map_err(|_| EntropyError::CoefficientOverflow)?;
    Ok(RUN_REMAP[table_index] + refinement)
}

/// [`signed`] for a level of a block, which is positive and below `i32::MAX`.
#[inline(always)]
const fn with_sign(level: i32, negative: bool) -> i32 {
    let mask = -(negative as i32);
    (level ^ mask).wrapping_sub(mask)
}

/// `magnitude` with the sign `negative` selects.
#[inline]
pub(super) fn signed(magnitude: i32, negative: bool) -> Result<i32, EntropyError> {
    // Sign bits are incompressible, so select the result without a branch;
    // only the unrepresentable negation of `i32::MIN` takes the error path.
    if negative && magnitude == i32::MIN {
        return Err(EntropyError::CoefficientOverflow);
    }
    let mask = -i32::from(negative);
    Ok((magnitude ^ mask).wrapping_sub(mask))
}

/// Reads the sign bit that follows a non-zero magnitude `value`.
#[inline]
pub(super) fn apply_sign(
    reader: &mut PacketBitReader<'_>,
    value: i32,
) -> Result<i32, EntropyError> {
    if value == 0 {
        return Ok(0);
    }
    signed(value, reader.read_bit()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_hp_scan_matches_materialized_blocks_and_errors() {
        let mut random = 0x75ad_0482_9763_1bcd_u64;
        let mut state = AcVlcState::new();
        let mut scan = AdaptiveHpScan::new();
        let mut successes = 0;
        let mut failures = 0;
        for iteration in 0..4096 {
            let mut bytes = [0; 32];
            for byte in &mut bytes {
                random ^= random << 13;
                random ^= random >> 7;
                random ^= random << 17;
                *byte = random.to_le_bytes()[0];
            }
            let class = if iteration & 1 == 0 {
                ComponentClass::Luma
            } else {
                ComponentClass::Chroma
            };
            let direction = if iteration & 2 == 0 {
                HpScanDirection::Horizontal
            } else {
                HpScanDirection::Vertical
            };
            // Exercise empty, truncated, malformed, and complete blocks while
            // carrying adaptive history across successful and failed packets.
            let bit_length = iteration % 257;
            let mut reader = PacketBitReader::with_bit_length(&bytes, bit_length).unwrap();
            let mut direct_reader = reader.clone();
            let mut direct_state = state.clone();
            let mut direct_scan = scan.clone();
            let mut expected = [0; 16];
            let mut actual = [0; 16];
            let block = decode_ac_block(&mut reader, FrequencyBand::Highpass, class, 1, &mut state);
            let direct = decode_hp_block(
                &mut direct_reader,
                class,
                &mut direct_state,
                &mut direct_scan,
                direction,
                &mut actual,
            );
            assert_eq!(reader.bit_position(), direct_reader.bit_position());
            assert_eq!(state, direct_state);
            match block {
                Ok(block) => {
                    // Each run/level pair placed through the scan in turn,
                    // from scan location one.
                    let mut index = 1;
                    for entry in block.entries() {
                        index += entry.run;
                        scan.place(direction, &mut expected, index, entry.level)
                            .unwrap();
                        index += 1;
                    }
                    assert_eq!(direct, Ok(block.non_zero_count()));
                    assert_eq!(actual, expected);
                    assert_eq!(direct_scan, scan);
                    successes += 1;
                }
                Err(error) => {
                    assert_eq!(direct, Err(error));
                    // A failed tile discards the partially updated direct scan.
                    failures += 1;
                }
            }
            state.adapt();
            if iteration % 16 == 15 {
                scan.reset_totals();
            }
        }
        assert!(successes > 1000, "successful blocks: {successes}");
        assert!(failures > 100, "failed blocks: {failures}");
    }

    #[test]
    fn windowed_blocks_match_checked_blocks() {
        let mut random = 0x1f3a_58c4_77b2_9e05_u64;
        let mut bytes = vec![0_u8; 4096];
        for byte in &mut bytes {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            // Sparse ones make escaped levels and long codes common.
            *byte = (random & (random >> 8) & (random >> 16)).to_le_bytes()[0];
            if random >> 63 == 0 {
                *byte = random.to_le_bytes()[3];
            }
        }
        let mut reader = PacketBitReader::new(&bytes);
        let mut checked = reader.clone();
        let mut state = AcVlcState::new();
        let mut checked_state = state.clone();
        let mut blocks = 0;
        while reader.window_of(MAX_BLOCK_BITS).is_some() {
            let chroma = blocks % 3 != 0;
            let start = if blocks % 5 == 0 { 10 } else { 1 };
            let mut windowed_entries = Vec::new();
            let windowed = decode_ac_coefficients(
                &mut reader,
                FrequencyBand::Highpass,
                if chroma {
                    ComponentClass::Chroma
                } else {
                    ComponentClass::Luma
                },
                start,
                &mut state,
                |run, index, level| {
                    windowed_entries.push((run, index, level));
                    Ok(())
                },
            );
            let mut checked_entries = Vec::new();
            let expected = checked_block(
                &mut checked,
                chroma,
                start,
                &mut checked_state,
                |run, index, level| {
                    checked_entries.push((run, index, level));
                    Ok(())
                },
            );
            assert_eq!(windowed, expected);
            assert_eq!(windowed_entries, checked_entries);
            assert_eq!(state, checked_state);
            if expected.is_err() {
                // A failed block leaves the readers where each stopped: go on
                // from one of them.
                checked = reader.clone();
                checked.read_bits(11).unwrap();
                reader.read_bits(11).unwrap();
            }
            assert_eq!(reader.bit_position(), checked.bit_position());
            state.adapt();
            checked_state.adapt();
            blocks += 1;
        }
        assert!(blocks > 200, "blocks: {blocks}");
    }

    #[test]
    fn hp_blocks_of_one_window_match_blocks_one_by_one() {
        let bytes: Vec<u8> = (0..16384_u32)
            .map(|index| (index.wrapping_mul(2_654_435_761) >> 11).to_le_bytes()[0])
            .collect();
        let order: Vec<usize> = (0..16).rev().collect();
        let mut successes = 0;
        for coded in (1..=u16::MAX).step_by(97) {
            let mut reader = PacketBitReader::new(&bytes);
            reader.read_bits(u8::try_from(coded % 61).unwrap()).unwrap();
            let mut single = reader.clone();
            let mut state = AcVlcState::new();
            let mut scan = AdaptiveHpScan::new();
            let (mut single_state, mut single_scan) = (state.clone(), scan.clone());
            let (mut blocks, mut expected) = ([[7; 16]; 16], [[7; 16]; 16]);
            let together = decode_hp_blocks(
                &mut reader,
                ComponentClass::Luma,
                &mut state,
                &mut scan,
                HpScanDirection::Vertical,
                &mut blocks,
                &order,
                coded,
            )
            .unwrap();
            let one_by_one =
                (0..16)
                    .filter(|nth| coded & (1 << nth) != 0)
                    .try_fold(0, |count, nth| {
                        let output = &mut expected[order[nth]];
                        *output = [0; 16];
                        decode_hp_block(
                            &mut single,
                            ComponentClass::Luma,
                            &mut single_state,
                            &mut single_scan,
                            HpScanDirection::Vertical,
                            output,
                        )
                        .map(|non_zero| count + i32::from(non_zero))
                    });
            assert_eq!(together, one_by_one);
            assert_eq!(reader.bit_position(), single.bit_position());
            assert_eq!(state, single_state);
            if together.is_ok() {
                assert_eq!(blocks, expected);
                assert_eq!(scan, single_scan);
                successes += 1;
            }
        }
        assert!(successes > 100, "successes: {successes}");
    }

    #[cfg_attr(miri, ignore = "exhaustive, scalar code only: too slow under Miri")]
    #[test]
    fn cached_runs_match_bit_serial_runs_and_errors() {
        for max_run in 0..=15_u8 {
            for pattern in 0_u16..=u16::MAX {
                let bytes = pattern.to_be_bytes();
                for bit_length in 0..=16 {
                    let mut serial = PacketBitReader::with_bit_length(&bytes, bit_length).unwrap();
                    let mut cached = serial.clone();
                    let expected = decode_run(&mut serial, max_run);
                    assert_eq!(decode_run_cached(&mut cached, max_run), expected);
                    assert_eq!(cached.bit_position(), serial.bit_position());
                }
            }
        }
    }

    #[test]
    fn dc_without_abs_level_uses_refinement_and_sign() {
        let mut reader = PacketBitReader::with_bit_length(&[0b1011_0000], 4).unwrap();
        let value = decode_dc_coefficient(
            &mut reader,
            3,
            false,
            ComponentClass::Luma,
            &mut DcVlcState::new(),
        )
        .unwrap();
        assert_eq!(value, -5);
    }

    #[test]
    fn dc_abs_level_table_zero_decodes_initial_level() {
        // ABS_LEVEL_INDEX 0 (`01`), no model bits, positive sign.
        let mut reader = PacketBitReader::with_bit_length(&[0b0100_0000], 3).unwrap();
        let value = decode_dc_coefficient(
            &mut reader,
            0,
            true,
            ComponentClass::Luma,
            &mut DcVlcState::new(),
        )
        .unwrap();
        assert_eq!(value, 1);
    }

    #[test]
    fn one_coefficient_block_decodes_first_index_table_one() {
        // FIRST_INDEX value 1 (`00010`) means zero run, magnitude one, last.
        let mut reader = PacketBitReader::with_bit_length(&[0b0001_0100], 6).unwrap();
        let block = decode_ac_block(
            &mut reader,
            FrequencyBand::Lowpass,
            ComponentClass::Luma,
            1,
            &mut AcVlcState::new(),
        )
        .unwrap();
        assert_eq!(block.entries(), &[RunLevel { run: 0, level: -1 }]);
        // Placed directly, scan location one is raster position four.
        let mut reader = PacketBitReader::with_bit_length(&[0b0001_0100], 6).unwrap();
        let mut coefficients = [0; 16];
        let count = decode_lp_block(
            &mut reader,
            ComponentClass::Luma,
            1,
            &mut AcVlcState::new(),
            &mut AdaptiveLpScan::new(),
            &mut coefficients,
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(coefficients[4], -1);
    }

    #[test]
    fn first_coefficient_reads_level_before_zero_run() {
        // FIRST_INDEX 6 (`00011`) carries both an absolute level and a run.
        // The syntax orders sign, absolute level (`01` => 2), then run
        // (`1` => 1), followed here by a final magnitude-one coefficient.
        let mut reader = PacketBitReader::with_bit_length(&[0b0001_1101, 0b1010_0000], 12).unwrap();
        let block = decode_ac_block(
            &mut reader,
            FrequencyBand::Highpass,
            ComponentClass::Luma,
            1,
            &mut AcVlcState::new(),
        )
        .unwrap();
        assert_eq!(
            block.entries(),
            &[
                RunLevel { run: 1, level: -2 },
                RunLevel { run: 0, level: 1 }
            ]
        );
        assert_eq!(reader.bits_remaining(), 0);
    }
}
