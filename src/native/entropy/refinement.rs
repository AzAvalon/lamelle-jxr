//! LP coefficient refinement and HP flexbits parsing.

use super::{
    EntropyError, PacketBitReader,
    coefficients::{apply_sign, signed},
};

pub(super) const TRANSPOSE: [usize; 16] = [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15];

/// Decode one HP flexbits value as specified by T.832 Table 85.
#[inline]
pub fn decode_flex(
    reader: &mut PacketBitReader<'_>,
    vlc_coefficient: i32,
    flex_bits: u8,
) -> Result<i32, EntropyError> {
    if flex_bits > 29 {
        return Err(EntropyError::InvalidParameter {
            parameter: "flexbits width",
            value: i64::from(flex_bits),
        });
    }
    let value = i32::try_from(reader.read_bits(flex_bits)?)
        .map_err(|_| EntropyError::CoefficientOverflow)?;
    match vlc_coefficient.cmp(&0) {
        core::cmp::Ordering::Greater => Ok(value),
        core::cmp::Ordering::Less => signed(value, true),
        core::cmp::Ordering::Equal if value == 0 => Ok(0),
        core::cmp::Ordering::Equal => apply_sign(reader, value),
    }
}

/// Decodes the flexbits of the fifteen HP positions of `block`, whose
/// VLC-coded parts it holds, in transpose order, and passes each position
/// with its refinement to `refine`, which replaces the VLC-coded part: once
/// the position's flexbits are read, as their sign depends on that part.
/// Every position is passed, with a refinement of zero where no flexbits
/// are left after `trim_flexbits`.
///
/// On error, positions already passed are refined: the caller must discard
/// the block, as it does along with the failed tile.
#[inline]
pub(crate) fn refine_flex_block(
    reader: &mut PacketBitReader<'_>,
    block: &mut [i32; 16],
    model_bits: u8,
    trim_flexbits: u8,
    mut refine: impl FnMut(&mut i32, i32),
) -> Result<(), EntropyError> {
    if model_bits > 15 {
        return Err(EntropyError::InvalidParameter {
            parameter: "HP model bits",
            value: i64::from(model_bits),
        });
    }
    if trim_flexbits > 15 {
        return Err(EntropyError::InvalidParameter {
            parameter: "trim flexbits",
            value: i64::from(trim_flexbits),
        });
    }
    let bits_left = model_bits.saturating_sub(trim_flexbits);
    if bits_left == 0 {
        for coefficient in &mut block[1..] {
            refine(coefficient, 0);
        }
        return Ok(());
    }
    // Flexbits are read from the reader's cache while it holds a
    // position's, and bit by bit once it does not, near the end of the
    // packet, where it then holds too few for every later position too.
    // The first loop calls nothing that is given the reader, so the
    // compiler keeps the reader's fields in registers through it.
    let mut next = 1;
    while let Some(&position) = TRANSPOSE.get(next) {
        let coefficient = &mut block[position];
        let Some(flex) = cached_flex(reader, *coefficient, bits_left) else {
            break;
        };
        refine(coefficient, flex << trim_flexbits);
        next += 1;
    }
    for &position in &TRANSPOSE[next..] {
        let coefficient = &mut block[position];
        let refinement = decode_flex(reader, *coefficient, bits_left)?
            .checked_shl(u32::from(trim_flexbits))
            .ok_or(EntropyError::CoefficientOverflow)?;
        refine(coefficient, refinement);
    }
    Ok(())
}

/// The flexbits of the fifteen HP positions of each block of `coefficients`
/// whose index `order` lists, in that order, where the packet holds the most
/// bits they can take: each position becomes its VLC-coded part shifted past
/// `model_bits`, plus its refinement. Returns whether a position left `i32`
/// (wrapped, as the caller then discards the blocks), or `None`, having read
/// and changed nothing, where the packet may end first, where there are no
/// flexbits to read, or for widths it does not take: the block by block
/// reads then take over.
///
/// The read position is the only state carried from one position to the
/// next, and each read is a single unaligned 64-bit load: no check of the
/// packet end per position.
pub(crate) fn refine_flex_blocks(
    reader: &mut PacketBitReader<'_>,
    coefficients: &mut [i32; 256],
    order: &[usize],
    model_bits: u8,
    trim_flexbits: u8,
) -> Option<bool> {
    if model_bits > 15 || trim_flexbits > 15 {
        return None;
    }
    let bits = model_bits.saturating_sub(trim_flexbits);
    if bits == 0 {
        return None;
    }
    // At most `bits` and a sign bit per position.
    let most = order.len() * 15 * (usize::from(bits) + 1);
    let (bytes, mut position) = reader.unread_window(most)?;
    let (bits, trim, shift) = (
        u32::from(bits),
        u32::from(trim_flexbits),
        u32::from(model_bits),
    );
    let blocks = coefficients.as_chunks_mut::<16>().0;
    let mut overflowed = false;
    for &block in order {
        let block = &mut blocks[block];
        // Three positions take at most 48 bits: one load serves them, and
        // the next load does not wait on each position's width.
        for positions in TRANSPOSE[1..].as_chunks::<3>().0 {
            let byte = position / 8;
            let mut window = bytes[byte..byte + 8]
                .try_into()
                .map_or(0, u64::from_be_bytes)
                << (position % 8);
            for &index in positions {
                // `bits` is 1 to 15: the magnitude, then the bit after it.
                let magnitude = (window >> (64 - bits)) as i32;
                let next_bit = ((window << bits) >> 63) as i32;
                let part = block[index];
                // A part of zero takes its sign from the bit after a non-zero
                // magnitude; any other part gives its own. Masks, not
                // branches: the parts and the bits are data.
                let explicit = part == 0 && magnitude != 0;
                let negative = (part >> 31) | -(i32::from(explicit) & next_bit);
                let refinement = ((magnitude ^ negative) - negative) << trim;
                let (value, overflow) = (part << shift).overflowing_add(refinement);
                block[index] = value;
                overflowed |= overflow;
                let consumed = bits + u32::from(explicit);
                window <<= consumed;
                position += consumed as usize;
            }
        }
    }
    reader.advance_to(position);
    Some(overflowed)
}

/// [`decode_flex`] for widths of at most 15 bits, served from the reader cache.
#[inline]
fn decode_flex_fast(
    reader: &mut PacketBitReader<'_>,
    vlc_coefficient: i32,
    flex_bits: u8,
) -> Result<i32, EntropyError> {
    match cached_flex(reader, vlc_coefficient, flex_bits) {
        Some(flex) => Ok(flex),
        None => decode_flex(reader, vlc_coefficient, flex_bits),
    }
}

/// [`decode_flex`] for widths of at most 15 bits where the reader's cache
/// holds the value and its sign; `None`, having read nothing, where it
/// does not.
#[inline]
fn cached_flex(
    reader: &mut PacketBitReader<'_>,
    vlc_coefficient: i32,
    flex_bits: u8,
) -> Option<i32> {
    debug_assert!(flex_bits <= 15);
    let (magnitude, negative) = reader.read_magnitude_and_sign(flex_bits, vlc_coefficient == 0)?;
    // At most 15 bits: the magnitude is within `i32`.
    let magnitude = magnitude.cast_signed();
    Some(if negative || vlc_coefficient < 0 {
        -magnitude
    } else {
        magnitude
    })
}

/// Refine the fifteen LP positions in the normative 4-by-4 transpose order.
pub fn decode_lp_refinement(
    reader: &mut PacketBitReader<'_>,
    coefficients: &mut [i32; 16],
    model_bits: u8,
) -> Result<(), EntropyError> {
    decode_lp_refinement_at(reader, coefficients, &TRANSPOSE[1..], model_bits)
}

/// Refine selected LP positions in the supplied normative traversal order.
pub fn decode_lp_refinement_at(
    reader: &mut PacketBitReader<'_>,
    coefficients: &mut [i32; 16],
    positions: &[usize],
    model_bits: u8,
) -> Result<(), EntropyError> {
    // Zero bits refine nothing and read nothing (a zero refinement takes no
    // sign), whatever the positions.
    if model_bits == 0
        && positions
            .iter()
            .all(|&position| position != 0 && position < 16)
    {
        return Ok(());
    }
    for &position in positions {
        if position == 0 || position >= coefficients.len() {
            return Err(EntropyError::InvalidParameter {
                parameter: "LP refinement position",
                value: i64::try_from(position).unwrap_or(i64::MAX),
            });
        }
        let refinement = if model_bits <= 15 {
            decode_flex_fast(reader, coefficients[position], model_bits)?
        } else {
            decode_flex(reader, coefficients[position], model_bits)?
        };
        coefficients[position] = coefficients[position]
            .checked_shl(u32::from(model_bits))
            .and_then(|value| value.checked_add(refinement))
            .ok_or(EntropyError::CoefficientOverflow)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{decode_flex, refine_flex_block, refine_flex_blocks};
    use crate::native::entropy::PacketBitReader;

    #[test]
    fn macroblock_flexbits_match_block_by_block() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state >> 33
        };
        let bytes: Vec<u8> = (0..4096).map(|_| next().to_le_bytes()[0]).collect();
        let order: Vec<usize> = (0..16).rev().collect();
        for model_bits in 0..=15_u8 {
            for trim_flexbits in 0..=15_u8 {
                let mut parts = [0_i32; 256];
                for part in &mut parts {
                    // Mostly zero parts, which take their sign from the stream.
                    *part = match next() % 4 {
                        0 => i32::try_from(next() % 64).unwrap() - 32,
                        _ => 0,
                    };
                }
                let mut fast = parts;
                let mut reader = PacketBitReader::new(&bytes);
                let result =
                    refine_flex_blocks(&mut reader, &mut fast, &order, model_bits, trim_flexbits);
                if model_bits <= trim_flexbits {
                    assert_eq!(result, None);
                    continue;
                }
                assert_eq!(result, Some(false));
                let mut slow = parts;
                let mut expected = PacketBitReader::new(&bytes);
                let shift = u32::from(model_bits);
                for &block in &order {
                    let block = (&mut slow[block * 16..block * 16 + 16]).try_into().unwrap();
                    refine_flex_block(
                        &mut expected,
                        block,
                        model_bits,
                        trim_flexbits,
                        |part, refinement| *part = (*part << shift) + refinement,
                    )
                    .unwrap();
                }
                assert_eq!(fast, slow, "model bits {model_bits}, trim {trim_flexbits}");
                assert_eq!(reader.bit_position(), expected.bit_position());
            }
        }
    }

    #[test]
    fn macroblock_flexbits_leave_the_packet_end_to_the_block_reads() {
        let bytes = [0xff_u8; 64];
        let mut parts = [0_i32; 256];
        let mut reader = PacketBitReader::new(&bytes);
        let order: Vec<usize> = (0..16).collect();
        assert_eq!(
            refine_flex_blocks(&mut reader, &mut parts, &order, 4, 0),
            None
        );
        assert_eq!(reader.bit_position(), 0);
        assert_eq!(parts, [0; 256]);
    }

    #[test]
    fn flex_sign_follows_vlc_part_or_explicit_sign() {
        let mut positive = PacketBitReader::with_bit_length(&[0b1100_0000], 2).unwrap();
        assert_eq!(decode_flex(&mut positive, 3, 2).unwrap(), 3);
        let mut negative = PacketBitReader::with_bit_length(&[0b1100_0000], 2).unwrap();
        assert_eq!(decode_flex(&mut negative, -3, 2).unwrap(), -3);
        let mut zero_vlc = PacketBitReader::with_bit_length(&[0b1110_0000], 3).unwrap();
        assert_eq!(decode_flex(&mut zero_vlc, 0, 2).unwrap(), -3);
    }
}
