//! The second transform of a whole 4 × 4 block macroblock, from its coefficients as the arena
//! holds them (16 a block, blocks in raster order) straight to its samples: one lane a block, so
//! no pass copies the coefficients into the sample rows first.

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use super::isa::Isa;
use crate::native::reconstruct::lanes::{BlockKernel, InverseTransform};

/// Exclusive magnitude bound of the transform's inputs.
const BOUND: u32 = InverseTransform::BOUND;

/// Whether there are vectors for [`inverse_macroblock`] and [`super::inverse_low`]: AVX2 or
/// AVX-512. Elsewhere the callers keep to the passes over sample rows, which have their own.
pub(crate) fn transforms_macroblocks() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    return Isa::current() >= Isa::Avx2;
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    false
}

/// Stores the samples of a macroblock of 16 blocks into `rows`, its 16 sample rows `width`
/// apart, from column `column`: the inverse core transform of each block of `high` with every
/// coefficient but the first multiplied by `multiplier`, and the first replaced by the block's
/// entry of `dc`. `high` of `None` stands for all zeros.
///
/// Returns `false` where there are no vectors for it, the samples are not within `rows`, or a
/// transform input may reach the bound: the caller takes the checked path, which writes every one
/// of the samples again.
pub(crate) fn inverse_macroblock(
    high: Option<&[i32; 256]>,
    multiplier: i32,
    dc: &[i32; 16],
    rows: &mut [i32],
    width: usize,
    column: usize,
) -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let inside = column.checked_add(16).is_some_and(|end| end <= width)
            && width.checked_mul(16).is_some_and(|len| len <= rows.len());
        if !inside || multiplier <= 0 {
            return false;
        }
        // A coefficient of at most this magnitude scales to at most the bound.
        let limit = BOUND / multiplier.cast_unsigned();
        match Isa::current() {
            #[cfg(feature = "avx512")]
            Isa::Avx512 if let Some(token) = super::vector::Avx512::detect() => {
                // SAFETY: the processor has AVX-512 (`Avx512::detect`).
                return unsafe {
                    x86::avx512(token, high, multiplier, limit, dc, rows, width, column)
                };
            }
            Isa::Avx2 if super::vector::Avx2::detect().is_some() => {
                // SAFETY: the processor has AVX2 (`Avx2::detect`).
                return unsafe { x86::avx2(high, multiplier, limit, dc, rows, width, column) };
            }
            _ => {}
        }
    }
    let _ = (high, multiplier, dc, rows, width, column, BOUND);
    false
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    use super::BOUND;
    use crate::native::reconstruct::lanes::inverse_core_transform_lanes;
    #[cfg(feature = "avx512")]
    use crate::simd::vector::{Avx512, V16, transpose_lanes, transpose_within};
    use crate::simd::vector::{V8, align_frame, transpose8_within};

    /// Whether every magnitude whose OR (less one for a negative value) is `bits`
    /// is at most `limit`.
    fn within(bits: u32, limit: u32) -> bool {
        bits < limit
    }

    #[cfg(feature = "avx512")]
    #[target_feature(enable = "avx2,avx512f,avx512bw,avx512vl")]
    pub(super) fn avx512(
        token: Avx512,
        high: Option<&[i32; 256]>,
        multiplier: i32,
        limit: u32,
        dc: &[i32; 16],
        rows: &mut [i32],
        width: usize,
        column: usize,
    ) -> bool {
        align_frame();
        let zero = _mm512_setzero_si512();
        // SAFETY: `dc` has 16 values: one unaligned load.
        let dc = unsafe { _mm512_loadu_si512(dc.as_ptr().cast()) };
        let magnitude = |v| _mm512_xor_si512(v, _mm512_srai_epi32::<31>(v));
        if !within(_mm512_reduce_or_epi32(magnitude(dc)).cast_unsigned(), BOUND) {
            return false;
        }
        let mut blocks = [zero; 16];
        // Magnitudes less one for negative values, for the bound; the values
        // themselves, for blocks that are all zero.
        let (mut bits, mut any) = (zero, zero);
        if let Some(high) = high {
            for (block, values) in blocks.iter_mut().zip(high.as_chunks::<16>().0) {
                // SAFETY: `values` has 16 values: one unaligned load.
                *block = unsafe { _mm512_loadu_si512(values.as_ptr().cast()) };
                bits = _mm512_or_si512(bits, magnitude(*block));
                any = _mm512_or_si512(any, *block);
            }
        }
        // The first coefficient of each block is not read.
        let bits = _mm512_mask_reduce_or_epi32(0xfffe, bits).cast_unsigned();
        if !within(bits, limit) {
            return false;
        }
        let mut values = [V16(zero); 16];
        if _mm512_mask_reduce_or_epi32(0xfffe, any) != 0 {
            // Blocks by element to elements by block.
            let quads: [[__m512i; 4]; 4] = core::array::from_fn(|q| {
                transpose_within(token, core::array::from_fn(|i| blocks[4 * q + i]))
            });
            let factor = _mm512_set1_epi32(multiplier);
            for j in 0..4 {
                let lanes = transpose_lanes(token, core::array::from_fn(|q| quads[q][j]));
                for (i, lane) in lanes.into_iter().enumerate() {
                    values[4 * i + j] = V16(_mm512_mullo_epi32(lane, factor));
                }
            }
            values[0] = V16(dc);
            inverse_core_transform_lanes(&mut values);
        } else {
            // A second copy of the transform, which the compiler reduces to
            // what a block of a DC coefficient alone takes.
            values[0] = V16(dc);
            inverse_core_transform_lanes(&mut values);
        }
        for (r, columns) in values.as_chunks::<4>().0.iter().enumerate() {
            let within = transpose_within(token, columns.map(|v| v.0));
            // One vector a sample row: row `r` of the four blocks of a block row.
            for (i, line) in transpose_lanes(token, within).into_iter().enumerate() {
                let start = (4 * i + r) * width + column;
                let target = &mut rows[start..start + 16];
                // SAFETY: `target` has 16 values: one unaligned store.
                unsafe { _mm512_storeu_si512(target.as_mut_ptr().cast(), line) };
            }
        }
        true
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn avx2(
        high: Option<&[i32; 256]>,
        multiplier: i32,
        limit: u32,
        dc: &[i32; 16],
        rows: &mut [i32],
        width: usize,
        column: usize,
    ) -> bool {
        align_frame();
        let zero = _mm256_setzero_si256();
        let magnitude = |v| _mm256_xor_si256(v, _mm256_srai_epi32::<31>(v));
        let reduce = |v: __m256i| {
            let mut lanes = [0_u32; 8];
            // SAFETY: `lanes` has 8 values: one unaligned store.
            unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast(), v) };
            lanes.into_iter().fold(0, |a, b| a | b)
        };
        // SAFETY: `dc` has 16 values: two unaligned loads of 8 within it.
        let dcs = unsafe {
            [
                _mm256_loadu_si256(dc.as_ptr().cast()),
                _mm256_loadu_si256(dc.as_ptr().add(8).cast()),
            ]
        };
        if !within(
            reduce(_mm256_or_si256(magnitude(dcs[0]), magnitude(dcs[1]))),
            BOUND,
        ) {
            return false;
        }
        let factor = _mm256_set1_epi32(multiplier);
        // Eight blocks, two block rows, a half.
        for (half, &dc) in dcs.iter().enumerate() {
            let mut values = [V8(zero); 16];
            let mut nonzero = false;
            if let Some(high) = high {
                let blocks = &high.as_chunks::<128>().0[half];
                // As in [`avx512`].
                let (mut bits, mut any) = (zero, zero);
                for (r, values) in values.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    // Row `r` of blocks `k` and `k + 4` in the halves of one vector.
                    let pairs = core::array::from_fn(|k| {
                        let pair: (&[i32; 4], &[i32; 4]) = (
                            blocks[16 * k + 4 * r..].first_chunk().unwrap_or(&[0; 4]),
                            blocks[16 * k + 64 + 4 * r..]
                                .first_chunk()
                                .unwrap_or(&[0; 4]),
                        );
                        // SAFETY: each half has 4 values: two unaligned loads.
                        unsafe {
                            _mm256_loadu2_m128i(pair.1.as_ptr().cast(), pair.0.as_ptr().cast())
                        }
                    });
                    for (c, lanes) in transpose8_within(pairs).into_iter().enumerate() {
                        // The first coefficient of each block is not read.
                        if (r, c) != (0, 0) {
                            bits = _mm256_or_si256(bits, magnitude(lanes));
                            any = _mm256_or_si256(any, lanes);
                            values[c] = V8(_mm256_mullo_epi32(lanes, factor));
                        }
                    }
                }
                if !within(reduce(bits), limit) {
                    return false;
                }
                nonzero = reduce(any) != 0;
            }
            if nonzero {
                values[0] = V8(dc);
                inverse_core_transform_lanes(&mut values);
            } else {
                // As in [`avx512`].
                values = [V8(zero); 16];
                values[0] = V8(dc);
                inverse_core_transform_lanes(&mut values);
            }
            for (r, columns) in values.as_chunks::<4>().0.iter().enumerate() {
                let [a, b, c, d] = transpose8_within(columns.map(|v| v.0));
                // Lane `i` of each holds row `r` of block row `i` of the half.
                for (i, [left, right]) in [
                    [
                        _mm256_permute2x128_si256::<0x20>(a, b),
                        _mm256_permute2x128_si256::<0x20>(c, d),
                    ],
                    [
                        _mm256_permute2x128_si256::<0x31>(a, b),
                        _mm256_permute2x128_si256::<0x31>(c, d),
                    ],
                ]
                .into_iter()
                .enumerate()
                {
                    let start = (8 * half + 4 * i + r) * width + column;
                    let target = &mut rows[start..start + 16];
                    let p = target.as_mut_ptr().cast::<__m256i>();
                    // SAFETY: `target` has 16 values: two unaligned stores of 8 within it.
                    unsafe { _mm256_storeu_si256(p, left) };
                    // SAFETY: as above.
                    unsafe { _mm256_storeu_si256(p.add(1), right) };
                }
            }
        }
        true
    }
}
