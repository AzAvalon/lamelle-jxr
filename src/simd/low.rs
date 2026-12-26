//! The first transform of 16 macroblocks of 16 blocks at once: their DC and low-pass
//! coefficients dequantized and inverse transformed, one lane a macroblock.

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use super::isa::Isa;
use crate::native::reconstruct::lanes::{BlockKernel, InverseTransform};

/// Exclusive magnitude bound of the transform's inputs.
const BOUND: u32 = InverseTransform::BOUND;

/// Replaces the quantized coefficients of each macroblock of `low` with its block DC
/// coefficients: the first multiplied by its entry of `dc_step` and the others by that of
/// `low_pass_step`, inverse core transformed, and doubled where `double`.
///
/// Returns `false`, with `low` as it was, where there are no vectors for it or a transform input
/// may reach the bound: the caller takes the checked path.
pub(crate) fn inverse_low(
    low: &mut [[i32; 16]; 16],
    dc_step: &[u32; 16],
    low_pass_step: &[u32; 16],
    double: bool,
) -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        // A doubled output keeps clear of `i32`'s bound with inputs this much smaller.
        let bound = if double { BOUND >> 4 } else { BOUND };
        // The largest magnitude each step scales to at most the bound; a step of zero, which
        // is an error, admits none.
        let limit = |step: u32| bound.checked_div(step);
        let mut limits = [[0; 16]; 2];
        for (limits, steps) in limits.iter_mut().zip([dc_step, low_pass_step]) {
            for (slot, &step) in limits.iter_mut().zip(steps) {
                let Some(value) = limit(step) else {
                    return false;
                };
                *slot = value;
            }
        }
        let steps = [dc_step, low_pass_step];
        match Isa::current() {
            #[cfg(feature = "avx512")]
            Isa::Avx512 if let Some(token) = super::vector::Avx512::detect() => {
                // SAFETY: the processor has AVX-512 (`Avx512::detect`).
                return unsafe { x86::avx512(token, low, steps, &limits, double) };
            }
            Isa::Avx2 if super::vector::Avx2::detect().is_some() => {
                // SAFETY: the processor has AVX2 (`Avx2::detect`).
                return unsafe { x86::avx2(low, steps, &limits, double) };
            }
            _ => {}
        }
    }
    let _ = (low, dc_step, low_pass_step, double, BOUND);
    false
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    use crate::native::reconstruct::lanes::{Lane, inverse_core_transform_lanes};
    #[cfg(feature = "avx512")]
    use crate::simd::vector::{Avx512, V16, transpose_lanes, transpose_within};
    use crate::simd::vector::{V8, align_frame, transpose8_within};

    #[cfg(feature = "avx512")]
    #[target_feature(enable = "avx2,avx512f,avx512bw,avx512vl")]
    pub(super) fn avx512(
        token: Avx512,
        low: &mut [[i32; 16]; 16],
        steps: [&[u32; 16]; 2],
        limits: &[[u32; 16]; 2],
        double: bool,
    ) -> bool {
        align_frame();
        // SAFETY: `values` has 16 values: one unaligned load.
        let load = |values: &[u32; 16]| unsafe { _mm512_loadu_si512(values.as_ptr().cast()) };
        // Its own inverse: macroblocks by element to elements by macroblock and back.
        let transpose = |rows: [__m512i; 16]| {
            let quads: [[__m512i; 4]; 4] = core::array::from_fn(|q| {
                transpose_within(token, core::array::from_fn(|i| rows[4 * q + i]))
            });
            let mut out = rows;
            for j in 0..4 {
                let lanes = transpose_lanes(token, core::array::from_fn(|q| quads[q][j]));
                for (i, lane) in lanes.into_iter().enumerate() {
                    out[4 * i + j] = lane;
                }
            }
            out
        };
        // SAFETY: each macroblock has 16 values: one unaligned load.
        let elements = transpose(core::array::from_fn(|m| unsafe {
            _mm512_loadu_si512(low[m].as_ptr().cast())
        }));
        let [dc_step, low_pass_step] = steps.map(load);
        let [dc_limit, low_pass_limit] = [load(&limits[0]), load(&limits[1])];
        let mut beyond = _mm512_cmpgt_epu32_mask(_mm512_abs_epi32(elements[0]), dc_limit);
        for &element in &elements[1..] {
            beyond |= _mm512_cmpgt_epu32_mask(_mm512_abs_epi32(element), low_pass_limit);
        }
        if beyond != 0 {
            return false;
        }
        let mut values = elements.map(|v| V16(_mm512_mullo_epi32(v, low_pass_step)));
        values[0] = V16(_mm512_mullo_epi32(elements[0], dc_step));
        inverse_core_transform_lanes(&mut values);
        if double {
            values = values.map(|v| v.add(v));
        }
        for (target, row) in low.iter_mut().zip(transpose(values.map(|v| v.0))) {
            // SAFETY: `target` has 16 values: one unaligned store.
            unsafe { _mm512_storeu_si512(target.as_mut_ptr().cast(), row) };
        }
        true
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn avx2(
        low: &mut [[i32; 16]; 16],
        steps: [&[u32; 16]; 2],
        limits: &[[u32; 16]; 2],
        double: bool,
    ) -> bool {
        align_frame();
        let load = |values: &[u32]| -> __m256i {
            let values = &values[..8];
            // SAFETY: `values` has 8 values: one unaligned load.
            unsafe { _mm256_loadu_si256(values.as_ptr().cast()) }
        };
        // Eight macroblocks a half; nothing is stored until both are within their limits.
        let mut halves = [[V8(_mm256_setzero_si256()); 16]; 2];
        for (half, (values, macroblocks)) in
            halves.iter_mut().zip(low.as_chunks::<8>().0).enumerate()
        {
            let [dc_step, low_pass_step] = steps.map(|step| load(&step[8 * half..]));
            let [dc_limit, low_pass_limit] =
                [load(&limits[0][8 * half..]), load(&limits[1][8 * half..])];
            // Set where a magnitude is beyond its limit.
            let mut beyond = _mm256_setzero_si256();
            for (r, values) in values.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                // Row `r` of macroblocks `k` and `k + 4` in the halves of one vector.
                let pairs = core::array::from_fn(|k| {
                    let row = |m: usize| macroblocks[m][4 * r..4 * r + 4].as_ptr().cast();
                    // SAFETY: each row has 4 values: two unaligned loads.
                    unsafe { _mm256_loadu2_m128i(row(k + 4), row(k)) }
                });
                for (c, lanes) in transpose8_within(pairs).into_iter().enumerate() {
                    let (step, limit) = if (r, c) == (0, 0) {
                        (dc_step, dc_limit)
                    } else {
                        (low_pass_step, low_pass_limit)
                    };
                    let magnitude = _mm256_abs_epi32(lanes);
                    let over = _mm256_xor_si256(_mm256_max_epu32(magnitude, limit), limit);
                    beyond = _mm256_or_si256(beyond, over);
                    values[c] = V8(_mm256_mullo_epi32(lanes, step));
                }
            }
            if _mm256_testz_si256(beyond, beyond) == 0 {
                return false;
            }
        }
        for (values, macroblocks) in halves.iter_mut().zip(low.as_chunks_mut::<8>().0) {
            inverse_core_transform_lanes(values);
            if double {
                *values = values.map(|v| v.add(v));
            }
            for (r, columns) in values.as_chunks::<4>().0.iter().enumerate() {
                for (k, pair) in transpose8_within(columns.map(|v| v.0))
                    .into_iter()
                    .enumerate()
                {
                    let (first, second) = macroblocks.split_at_mut(4);
                    let (first, second) = (
                        &mut first[k][4 * r..4 * r + 4],
                        &mut second[k][4 * r..4 * r + 4],
                    );
                    // SAFETY: each row has 4 values: two unaligned stores.
                    unsafe {
                        _mm256_storeu2_m128i(
                            second.as_mut_ptr().cast(),
                            first.as_mut_ptr().cast(),
                            pair,
                        );
                    }
                }
            }
        }
        true
    }
}
