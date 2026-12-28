//! Every vector kernel against the scalar code, on random and extreme inputs, at every
//! instruction set of the processor (`isa::with`). Under Miri the inputs are fewer.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::isa;
use crate::native::reconstruct::lanes::{BlockKernel, InverseTransform, Postfilter, apply_block};
use crate::native::reconstruct::rounding::{self, Factors};
use crate::native::reconstruct::{
    ComponentStrip, MacroblockSource, MacroblockView, ReconstructionConfig, ReconstructionError,
    TilePartition,
};
use crate::types::{BandPresence, OverlapMode, QuantizerSet};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value of magnitude below `bound`, or an extreme one now and then.
    fn value(&mut self, bound: u32) -> i32 {
        let r = self.next();
        match r % 64 {
            0 => i32::MAX,
            1 => i32::MIN,
            2 => bound.cast_signed(),
            3 => -bound.cast_signed(),
            _ => {
                let magnitude = ((r >> 8) % u64::from(bound)) as i32;
                if r & 1 == 0 { magnitude } else { -magnitude }
            }
        }
    }
}

fn rounds() -> usize {
    if cfg!(miri) { 4 } else { 300 }
}

/// The ISAs of this processor but scalar.
fn vector_isas() -> Vec<&'static str> {
    isa::available()
        .into_iter()
        .filter(|it| *it != "scalar")
        .collect()
}

#[test]
fn the_sample_scale_is_the_scalar_one() {
    let mut rng = Rng(0x5ca1_e5ca);
    let gain = 4_194_464;
    let bound = rounding::LEVEL_BOUND;
    for _ in 0..rounds() {
        let factors: Vec<Factors> = (0..1 + rng.next() % 61)
            .map(|_| {
                let divisor = 4_000_000 + (rng.next() % (1 << 28)) as i64;
                let bias = (rng.next() % (1 << 30)) as i64 - (1 << 29);
                Factors::new(gain, divisor, bias).unwrap()
            })
            .collect();
        let length = (rng.next() % 70) as usize;
        let columns: Vec<usize> = (0..length)
            .map(|_| (rng.next() % factors.len() as u64) as usize)
            .collect();
        let levels: Vec<i32> = (0..length)
            .map(|_| {
                // within the bound, and at its ends and zero now and then
                let value = rng.value(bound);
                match rng.next() % 16 {
                    0 => 0,
                    _ => value.clamp(-bound.cast_signed(), bound.cast_signed() - 1),
                }
            })
            .collect();
        let expected: Vec<i32> = levels
            .iter()
            .zip(&columns)
            .map(|(&level, &column)| factors[column].level(level, gain as f64))
            .collect();
        for name in isa::available() {
            let mut row = levels.clone();
            isa::with(name, || {
                rounding::scale_row(&mut row, &columns, &factors, gain as f64);
            });
            assert_eq!(row, expected, "{name}");
        }
    }
}

/// `LAMELLE_JXR_EXPECT_ISA` names a level that this run must cover: a processor or a build without
/// it fails here, where the other tests would pass without a word.
#[test]
fn covers_the_expected_isa() {
    if let Ok(name) = std::env::var("LAMELLE_JXR_EXPECT_ISA") {
        let available = isa::available();
        assert!(available.contains(&name.as_str()), "{name}: {available:?}");
    }
}

fn band_matches<K: BlockKernel>(bound: u32) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..rounds() {
        // widths that leave remainders of every size after groups of 16 and 32
        let width = 4 * (1 + round % 23);
        let limit = if round % 3 == 0 { bound } else { 4096 };
        let band: Vec<i32> = (0..width * 4).map(|_| rng.value(limit)).collect();
        let mut expected = band.clone();
        let mut rows = crate::native::reconstruct::lanes::band_rows(&mut expected, width);
        let mut x = 0;
        let mut expected_error = None;
        while x + 4 <= width {
            if let Err(error) =
                crate::native::reconstruct::lanes::checked_window(&mut rows, x, apply_block::<K>)
            {
                expected_error = Some(error);
                break;
            }
            x += 4;
        }
        for name in vector_isas() {
            let mut actual = band.clone();
            let result = isa::with(name, || {
                super::filter_band::<K>(&mut actual, width, 0, width)
            });
            let result = result.unwrap();
            match &expected_error {
                Some(_) => assert!(result.is_err(), "{name} round {round}: no error"),
                None => {
                    assert!(result.is_ok(), "{name} round {round}: {result:?}");
                    assert_eq!(actual, expected, "{name} round {round} width {width}");
                }
            }
        }
    }
}

#[test]
fn transform_lanes_match_scalar() {
    band_matches::<InverseTransform>(InverseTransform::BOUND);
}

#[test]
fn overlap_lanes_match_scalar() {
    band_matches::<Postfilter>(Postfilter::BOUND);
}

#[test]
fn pack_matches_scalar() {
    let mut rng = Rng(7);
    for round in 0..rounds() {
        let len = round % 100;
        let source: Vec<i32> = (0..len).map(|_| rng.value(1 << 12)).collect();
        let (addition, shift) = if round % 2 == 0 { (128, 0) } else { (1027, 3) };
        let expected: Vec<u8> = source
            .iter()
            .map(|&s| ((s.wrapping_add(addition) >> shift).clamp(0, 255)) as u8)
            .collect();
        for name in vector_isas() {
            let mut out = vec![0; len];
            let (done, peak) =
                isa::with(name, || super::pack_u8(&source, &mut out, addition, shift)).unwrap();
            assert_eq!(out[..done], expected[..done], "{name} round {round}");
            assert_eq!(
                peak,
                source[..done].iter().copied().max().unwrap_or(i32::MIN),
                "{name}"
            );
        }
    }
}

#[test]
fn yuv_rgb_matches_scalar() {
    let mut rng = Rng(11);
    for round in 0..rounds() {
        let pixels = round % 70;
        let planes: [Vec<i32>; 3] =
            core::array::from_fn(|_| (0..pixels).map(|_| rng.value(1 << 11)).collect());
        let scale = super::Scale8 {
            addition: if round % 2 == 0 { 128 } else { 1027 },
            shift: (round % 2 * 3) as u32,
            post_shift: 0,
            maximum: 255,
        };
        let reverse = round % 4 < 2;
        let mut expected = vec![0_u8; pixels * 3];
        let mut bits = 0_u32;
        for (i, pixel) in expected.chunks_mut(3).enumerate() {
            let (y, u, v) = (planes[0][i], planes[1][i], planes[2][i]);
            bits |= y.unsigned_abs() | u.unsigned_abs() | v.unsigned_abs();
            let t = u.wrapping_neg();
            let g = y.wrapping_sub(t >> 1);
            let r = t.wrapping_add(g).wrapping_sub(v.wrapping_sub(v >> 1));
            let b = v.wrapping_add(r);
            let (first, last) = if reverse { (b, r) } else { (r, b) };
            let s = |c: i32| {
                (((c.wrapping_add(scale.addition)) >> scale.shift) << scale.post_shift)
                    .clamp(0, 255) as u8
            };
            pixel.copy_from_slice(&[s(first), s(g), s(last)]);
        }
        for name in vector_isas() {
            let mut out = vec![0; pixels * 3];
            let rows = [&planes[0][..], &planes[1][..], &planes[2][..]];
            let Some((done, got)) =
                isa::with(name, || super::yuv_rgb8(rows, &mut out, reverse, scale))
            else {
                let has_kernel = !matches!(name, "sse2" | "simd128");
                assert!(!has_kernel, "{name} round {round}: no kernel");
                continue;
            };
            assert_eq!(
                out[..done * 3],
                expected[..done * 3],
                "{name} round {round}"
            );
            let want = (0..done).fold(0, |want, i| {
                want | planes[0][i].unsigned_abs()
                    | planes[1][i].unsigned_abs()
                    | planes[2][i].unsigned_abs()
            });
            assert_eq!(got, want, "{name} round {round}");
            let _ = bits;
        }
    }
}

/// What [`super::inverse_macroblock`] stores in `rows`, by the checked scalar code. Returns
/// whether every value is within `i32`.
fn scalar_macroblock(
    high: Option<&[i32; 256]>,
    multiplier: i32,
    dc: &[i32; 16],
    rows: &mut [i32],
    width: usize,
    column: usize,
) -> bool {
    let mut exact = true;
    for (k, &dc) in dc.iter().enumerate() {
        let mut block: [i32; 16] = core::array::from_fn(|i| high.map_or(0, |it| it[k * 16 + i]));
        for value in block.iter_mut().skip(1) {
            exact &= value.checked_mul(multiplier).is_some();
            *value = value.wrapping_mul(multiplier);
        }
        block[0] = dc;
        exact &= apply_block::<InverseTransform>(&mut block).is_ok();
        for (line, values) in block.chunks(4).enumerate() {
            let start = (k / 4 * 4 + line) * width + column + k % 4 * 4;
            rows[start..start + 4].copy_from_slice(values);
        }
    }
    exact
}

#[test]
fn macroblock_matches_scalar() {
    let mut rng = Rng(5);
    for round in 0..rounds() {
        let multiplier = [1, 3, 16, 1 << 20, i32::MAX][round % 5];
        let limit = match round % 3 {
            0 => 4096,
            1 => 1,
            _ => InverseTransform::BOUND / multiplier.cast_unsigned() + 2,
        };
        let mut high = [0_i32; 256];
        for value in &mut high {
            // extremes in one round of sixteen only, so that most blocks take the vectors
            let small = (rng.next() % (2 * u64::from(limit))) as i32 - limit.cast_signed();
            *value = if round % 16 == 15 {
                rng.value(limit)
            } else {
                small
            };
        }
        let dc: [i32; 16] = core::array::from_fn(|_| (rng.next() % 8192) as i32 - 4096);
        let zeros = round % 8 == 0;
        let width = 16 + 4 * (round % 5);
        let column = width - 16;
        let high = (!zeros).then_some(&high);
        let mut expected = vec![7; width * 16];
        let exact = scalar_macroblock(high, multiplier, &dc, &mut expected, width, column);
        let plain = round % 16 != 15 && limit <= 4096 && multiplier <= 16;
        for name in vector_isas() {
            let has_kernel = matches!(name, "avx2" | "avx512");
            let mut actual = vec![7; width * 16];
            let done = isa::with(name, || {
                super::inverse_macroblock(high, multiplier, &dc, &mut actual, width, column)
            });
            if done {
                assert!(exact, "{name} round {round}");
                assert_eq!(actual, expected, "{name} round {round}");
            } else {
                assert!(!plain || !has_kernel, "{name} round {round} declined");
            }
        }
    }
}

/// The DC coefficients of the blocks on both sides of the bound: their magnitudes, less one for
/// a negative value, are below it.
#[test]
fn macroblock_dc_bound() {
    const BOUND: i32 = 1 << 25;
    let coefficients: [i32; 256] = core::array::from_fn(|i| i as i32 % 7 - 3);
    for high in [None, Some(&coefficients)] {
        for block in [0, 7, 8, 15] {
            for (value, taken) in [
                (BOUND - 1, true),
                (-BOUND, true),
                (BOUND, false),
                (-BOUND - 1, false),
            ] {
                let mut dc: [i32; 16] = core::array::from_fn(|i| i as i32 - 8);
                dc[block] = value;
                let mut expected = [7; 256];
                assert!(scalar_macroblock(high, 3, &dc, &mut expected, 16, 0));
                for name in vector_isas() {
                    let has_kernel = matches!(name, "avx2" | "avx512");
                    let mut actual = [7; 256];
                    let done = isa::with(name, || {
                        super::inverse_macroblock(high, 3, &dc, &mut actual, 16, 0)
                    });
                    assert_eq!(done, taken && has_kernel, "{name} block {block} dc {value}");
                    if done {
                        assert_eq!(actual, expected, "{name} block {block} dc {value}");
                    }
                }
            }
        }
    }
}

/// `low` as [`super::inverse_low`] leaves it, by the checked scalar code: `None` where a value is
/// beyond `i32`.
fn scalar_low(
    low: &[[i32; 16]; 16],
    dc: &[u32; 16],
    low_pass: &[u32; 16],
    double: bool,
) -> Option<[[i32; 16]; 16]> {
    let mut out = *low;
    for (m, block) in out.iter_mut().enumerate() {
        for (k, value) in block.iter_mut().enumerate() {
            let step = if k == 0 { dc[m] } else { low_pass[m] };
            *value = i32::try_from(i64::from(*value) * i64::from(step)).ok()?;
        }
        apply_block::<InverseTransform>(block).ok()?;
        if double {
            for value in block {
                *value = value.checked_mul(2)?;
            }
        }
    }
    Some(out)
}

#[test]
fn low_matches_scalar() {
    let mut rng = Rng(13);
    for round in 0..rounds() {
        let double = round % 2 == 0;
        let plain = round % 8 != 7;
        let mut steps = || -> [u32; 16] {
            core::array::from_fn(|_| {
                if !plain && rng.next().is_multiple_of(64) {
                    u32::MAX
                } else {
                    1 + (rng.next() % 512) as u32
                }
            })
        };
        let (dc, low_pass) = (steps(), steps());
        let low: [[i32; 16]; 16] = core::array::from_fn(|_| {
            core::array::from_fn(|_| {
                let small = (rng.next() % 512) as i32 - 256;
                if plain { small } else { rng.value(1 << 16) }
            })
        });
        let expected = scalar_low(&low, &dc, &low_pass, double);
        for name in vector_isas() {
            let has_kernel = matches!(name, "avx2" | "avx512");
            let mut actual = low;
            let done = isa::with(name, || {
                super::inverse_low(&mut actual, &dc, &low_pass, double)
            });
            if done {
                assert_eq!(Some(actual), expected, "{name} round {round}");
            } else {
                assert!(!plain || !has_kernel, "{name} round {round} declined");
                assert_eq!(actual, low, "{name} round {round}");
            }
        }
    }
}

/// One coefficient at the largest magnitude its step allows, then one beyond it.
#[test]
fn low_limits() {
    for (double, bound) in [(false, 1_u32 << 25), (true, 1 << 21)] {
        for step in [1, 3, 16, 1000, bound] {
            let limit = (bound / step).cast_signed();
            for (macroblock, element) in [(0, 0), (7, 1), (8, 0), (15, 15)] {
                let mut steps = [[5; 16]; 2];
                steps[usize::from(element != 0)][macroblock] = step;
                let [dc, low_pass] = steps;
                for value in [limit, -limit, limit + 1, -limit - 1] {
                    let mut low: [[i32; 16]; 16] = core::array::from_fn(|m| {
                        core::array::from_fn(|k| (m * 5 + k) as i32 % 3 - 1)
                    });
                    low[macroblock][element] = value;
                    let expected = scalar_low(&low, &dc, &low_pass, double).unwrap();
                    let taken = value.abs() <= limit;
                    for name in vector_isas() {
                        let has_kernel = matches!(name, "avx2" | "avx512");
                        let case = format!(
                            "{name} double {double} step {step} at {macroblock},{element}: {value}"
                        );
                        let mut actual = low;
                        let done = isa::with(name, || {
                            super::inverse_low(&mut actual, &dc, &low_pass, double)
                        });
                        assert_eq!(done, taken && has_kernel, "{case}");
                        assert_eq!(actual, if done { expected } else { low }, "{case}");
                    }
                }
            }
        }
    }
}

/// A row of macroblocks by their high-pass coefficients.
struct Row<'a>(&'a [[i32; 256]]);

impl MacroblockSource for Row<'_> {
    fn macroblock(&self, x: usize, _: usize) -> Result<MacroblockView<'_>, ReconstructionError> {
        Ok(MacroblockView {
            low: core::array::from_fn(|i| (x * 16 + i) as i32 * 9 - 200),
            high: &self.0[x],
            high_pass_zero: false,
            quantizers: QuantizerSet {
                dc: 4,
                low_pass: 3,
                high_pass: 1,
            },
            bands: BandPresence::All,
        })
    }
}

/// A macroblock with a coefficient beyond the bound, between two that the vectors take. The AVX2
/// kernel transforms blocks 0 to 7 first: from block 8 on, it gives up on a macroblock half of
/// which it has stored.
#[test]
fn strip_with_a_declined_macroblock_matches_scalar() {
    let config = ReconstructionConfig {
        macroblock_origin_x: 0,
        macroblock_origin_y: 0,
        macroblocks_x: 3,
        macroblocks_y: 1,
        block_columns: 4,
        block_rows: 4,
        scale_after_first_transform: false,
        overlap: OverlapMode::None,
        tiles: TilePartition {
            column_boundaries: vec![0, 3],
            row_boundaries: vec![0, 1],
            hard_boundaries: false,
        },
    };
    let mut rng = Rng(17);
    for block in [0, 7, 8, 12, 15] {
        let mut row: [[i32; 256]; 3] =
            core::array::from_fn(|_| core::array::from_fn(|_| (rng.next() % 512) as i32 - 256));
        row[1][block * 16 + 6] = (1 << 25) + 1;
        let samples = |name| {
            isa::with(name, || {
                let mut strip = ComponentStrip::default();
                strip.begin(&config, None, 0, 1).unwrap();
                strip.push_rows(&Row(&row), 0..1).unwrap();
                strip.flush().unwrap();
                assert_eq!(strip.finished(), 16);
                strip.rows(0..16).to_vec()
            })
        };
        let expected = samples("scalar");
        for name in vector_isas() {
            assert_eq!(samples(name), expected, "{name} block {block}");
        }
    }
}
