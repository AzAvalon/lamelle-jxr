//! YUV 4:4:4 (the reversible colour transform of T.832) to interleaved 8-bit RGB or BGR, with the
//! output scale `clamp(((s + addition) >> shift) << post_shift, 0, maximum)` of each channel.

use super::isa::Isa;
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use super::vector::align_frame;

/// The output scale of a channel.
#[cfg_attr(
    not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")),
    allow(dead_code, reason = "no kernel on this target")
)]
#[derive(Clone, Copy)]
pub(crate) struct Scale8 {
    pub(crate) addition: i32,
    pub(crate) shift: u32,
    pub(crate) post_shift: u32,
    pub(crate) maximum: i32,
}

/// Converts the first pixels of `y`, `u`, `v` into `out` (3 bytes a pixel; blue first when
/// `reverse`), as many as the vectors take; returns how many, and the OR of the magnitudes of
/// their samples. `None` when there are no vectors for it.
#[cfg_attr(
    not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")),
    allow(unused_variables, reason = "no kernel on this target")
)]
pub(crate) fn yuv_rgb8(
    [y, u, v]: [&[i32]; 3],
    out: &mut [u8],
    reverse: bool,
    scale: Scale8,
) -> Option<(usize, u32)> {
    if !(0..=255).contains(&scale.maximum) {
        return None;
    }
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[target_feature(enable = "avx2")]
    fn avx2(
        _token: super::vector::Avx2,
        planes: [&[i32]; 3],
        out: &mut [u8],
        reverse: bool,
        scale: Scale8,
    ) -> (usize, u32) {
        align_frame();
        x86::avx2(planes, out, reverse, scale)
    }
    #[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
    #[target_feature(enable = "avx2,avx512f,avx512bw,avx512vl,avx512vbmi")]
    fn avx512(
        _token: super::vector::Avx512,
        planes: [&[i32]; 3],
        out: &mut [u8],
        reverse: bool,
        scale: Scale8,
    ) -> (usize, u32) {
        align_frame();
        x86::avx512(planes, out, reverse, scale)
    }
    match Isa::current() {
        #[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
        Isa::Avx512 => {
            let token = super::vector::Avx512::detect()?;
            // SAFETY: the processor has AVX-512 (`Avx512::detect`).
            Some(unsafe { avx512(token, [y, u, v], out, reverse, scale) })
        }
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        Isa::Avx2 => {
            let token = super::vector::Avx2::detect()?;
            // SAFETY: the processor has AVX2 (`Avx2::detect`).
            Some(unsafe { avx2(token, [y, u, v], out, reverse, scale) })
        }
        #[cfg(target_arch = "aarch64")]
        Isa::Neon => Some(neon([y, u, v], out, reverse, scale)),
        _ => None,
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    use super::Scale8;

    #[cfg(feature = "avx512")]
    /// AVX-512, 16 pixels a step, the last one masked: every pixel; called from a function
    /// with AVX-512 F, BW, VL and VBMI enabled only.
    #[inline(always)]
    pub(super) fn avx512(
        [y, u, v]: [&[i32]; 3],
        out: &mut [u8],
        reverse: bool,
        scale: Scale8,
    ) -> (usize, u32) {
        let pixels = y.len().min(u.len()).min(v.len()).min(out.len() / 3);
        // The three low bytes of each of 16 pixels held a dword a pixel.
        const ORDER: [u8; 64] = {
            let mut order = [0; 64];
            let mut i = 0;
            while i < 48 {
                order[i] = (i / 3 * 4 + i % 3) as u8;
                i += 1;
            }
            order
        };
        // SAFETY: AVX-512 (the caller's `target_feature`); `ORDER` has 64 bytes.
        let (add, shift, post, maximum, zero, order) = unsafe {
            (
                _mm512_set1_epi32(scale.addition),
                _mm_cvtsi32_si128(scale.shift.cast_signed()),
                _mm_cvtsi32_si128(scale.post_shift.cast_signed()),
                _mm512_set1_epi32(scale.maximum),
                _mm512_setzero_si512(),
                _mm512_loadu_si512(ORDER.as_ptr().cast()),
            )
        };
        // SAFETY: as above.
        let mut bits = unsafe { _mm512_setzero_si512() };
        let (y, u, v) = (&y[..pixels], &u[..pixels], &v[..pixels]);
        let out = &mut out[..pixels * 3];
        for (((y, u), v), target) in y
            .chunks(16)
            .zip(u.chunks(16))
            .zip(v.chunks(16))
            .zip(out.chunks_mut(48))
        {
            // Every plane's chunk has `count` values and `target` three times as many bytes.
            let count = y.len();
            let lanes: __mmask16 = u16::MAX >> (16 - count);
            let bytes: __mmask64 = u64::MAX >> (64 - 3 * count);
            let load = |plane: &[i32]| {
                // SAFETY: `plane` has `count` values, which the mask keeps the load to.
                unsafe { _mm512_maskz_loadu_epi32(lanes, plane.as_ptr()) }
            };
            let (yy, uu, vv) = (load(y), load(u), load(v));
            // SAFETY: AVX-512 (the caller's `target_feature`).
            let pixels = unsafe {
                bits = _mm512_or_si512(
                    bits,
                    _mm512_or_si512(
                        _mm512_abs_epi32(yy),
                        _mm512_or_si512(_mm512_abs_epi32(uu), _mm512_abs_epi32(vv)),
                    ),
                );
                let t = _mm512_sub_epi32(zero, uu);
                let green = _mm512_sub_epi32(yy, _mm512_srai_epi32::<1>(t));
                let red = _mm512_sub_epi32(
                    _mm512_add_epi32(t, green),
                    _mm512_sub_epi32(vv, _mm512_srai_epi32::<1>(vv)),
                );
                let blue = _mm512_add_epi32(vv, red);
                let (first, last) = if reverse { (blue, red) } else { (red, blue) };
                let [first, green, last] = [first, green, last].map(|c| {
                    let c =
                        _mm512_sll_epi32(_mm512_sra_epi32(_mm512_add_epi32(c, add), shift), post);
                    _mm512_min_epi32(_mm512_max_epi32(c, zero), maximum)
                });
                // Each is at most 255.
                let both = _mm512_or_si512(first, _mm512_slli_epi32::<8>(green));
                let all = _mm512_or_si512(both, _mm512_slli_epi32::<16>(last));
                _mm512_permutexvar_epi8(order, all)
            };
            // SAFETY: `target` has `3 * count` bytes, which the mask keeps the store to.
            unsafe { _mm512_mask_storeu_epi8(target.as_mut_ptr().cast(), bytes, pixels) };
        }
        // SAFETY: AVX-512 (the caller's `target_feature`).
        let bits = unsafe { _mm512_reduce_or_epi32(bits) };
        (pixels, bits.cast_unsigned())
    }

    /// AVX2, 8 pixels a step; called from a function with AVX2 enabled only.
    #[inline(always)]
    pub(super) fn avx2(
        [y, u, v]: [&[i32]; 3],
        out: &mut [u8],
        reverse: bool,
        scale: Scale8,
    ) -> (usize, u32) {
        let pixels = y.len().min(u.len()).min(v.len()).min(out.len() / 3);
        let mut done = 0;
        // SAFETY: AVX2 (the caller's `target_feature`).
        let (add, shift, post, maximum, zero, order) = unsafe {
            (
                _mm256_set1_epi32(scale.addition),
                _mm_cvtsi32_si128(scale.shift.cast_signed()),
                _mm_cvtsi32_si128(scale.post_shift.cast_signed()),
                _mm256_set1_epi32(scale.maximum),
                _mm256_setzero_si256(),
                _mm256_setr_epi8(
                    0, 4, 8, 1, 5, 9, 2, 6, 10, 3, 7, 11, -1, -1, -1, -1, 0, 4, 8, 1, 5, 9, 2, 6,
                    10, 3, 7, 11, -1, -1, -1, -1,
                ),
            )
        };
        // SAFETY: as above.
        let mut bits = unsafe { _mm256_setzero_si256() };
        // A step stores 28 bytes: it runs while they are within `out`.
        while done + 8 <= pixels && (done + 8) * 3 + 4 <= out.len() {
            let load = |plane: &[i32]| -> Option<__m256i> {
                let lanes: &[i32; 8] = plane.get(done..done + 8)?.try_into().ok()?;
                // SAFETY: `lanes` has 8 values: one unaligned load.
                Some(unsafe { _mm256_loadu_si256(lanes.as_ptr().cast::<__m256i>()) })
            };
            let (Some(yy), Some(uu), Some(vv)) = (load(y), load(u), load(v)) else {
                break;
            };
            let Some(target) = out.get_mut(done * 3..done * 3 + 28) else {
                break;
            };
            // SAFETY: AVX2 (the caller's `target_feature`).
            let bytes = unsafe {
                bits = _mm256_or_si256(
                    bits,
                    _mm256_or_si256(
                        _mm256_abs_epi32(yy),
                        _mm256_or_si256(_mm256_abs_epi32(uu), _mm256_abs_epi32(vv)),
                    ),
                );
                let t = _mm256_sub_epi32(zero, uu);
                let green = _mm256_sub_epi32(yy, _mm256_srai_epi32::<1>(t));
                let red = _mm256_sub_epi32(
                    _mm256_add_epi32(t, green),
                    _mm256_sub_epi32(vv, _mm256_srai_epi32::<1>(vv)),
                );
                let blue = _mm256_add_epi32(vv, red);
                let (first, last) = if reverse { (blue, red) } else { (red, blue) };
                let [first, green, last] = [first, green, last].map(|c| {
                    let c =
                        _mm256_sll_epi32(_mm256_sra_epi32(_mm256_add_epi32(c, add), shift), post);
                    _mm256_min_epi32(_mm256_max_epi32(c, zero), maximum)
                });
                let bytes = _mm256_packus_epi16(
                    _mm256_packs_epi32(first, green),
                    _mm256_packs_epi32(last, zero),
                );
                _mm256_shuffle_epi8(bytes, order)
            };
            // Both stores through the pointer of all 28 bytes: the first writes 16 bytes from 0,
            // of which the second overwrites the last 4 with its 16 from 12.
            let target = target.as_mut_ptr();
            // SAFETY: AVX2; bytes 0 to 15 of `target`.
            unsafe {
                _mm_storeu_si128(target.cast::<__m128i>(), _mm256_castsi256_si128(bytes));
            };
            // SAFETY: AVX2; bytes 12 to 27 of `target`.
            unsafe {
                _mm_storeu_si128(
                    target.add(12).cast::<__m128i>(),
                    _mm256_extracti128_si256::<1>(bytes),
                );
            };
            done += 8;
        }
        let mut lanes = [0_u32; 8];
        // SAFETY: `lanes` has 8 values: one unaligned store.
        unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast::<__m256i>(), bits) };
        (done, lanes.into_iter().fold(0, |a, b| a | b))
    }
}

/// NEON, 16 pixels a step, then 8.
#[cfg(target_arch = "aarch64")]
#[allow(clippy::multiple_unsafe_ops_per_block)]
fn neon([y, u, v]: [&[i32]; 3], out: &mut [u8], reverse: bool, scale: Scale8) -> (usize, u32) {
    use core::arch::aarch64::*;
    let pixels = y.len().min(u.len()).min(v.len()).min(out.len() / 3);
    let mut done = 0;
    // SAFETY: NEON is part of the target.
    let (add, shift, post, maximum, zero) = unsafe {
        (
            vdupq_n_s32(scale.addition),
            vdupq_n_s32(-scale.shift.cast_signed()),
            vdupq_n_s32(scale.post_shift.cast_signed()),
            vdupq_n_s32(scale.maximum),
            vdupq_n_s32(0),
        )
    };
    // SAFETY: as above.
    let mut bits = unsafe { vdupq_n_u32(0) };
    let half = |plane: &[i32], at: usize| {
        // SAFETY: `plane` has 4 values from `at`: one load within it.
        unsafe { vld1q_s32(plane[at..at + 4].as_ptr()) }
    };
    let convert = |yy: int32x4_t, uu: int32x4_t, vv: int32x4_t| {
        // SAFETY: NEON is part of the target.
        unsafe {
            let magnitude = vorrq_u32(
                vreinterpretq_u32_s32(vabsq_s32(yy)),
                vorrq_u32(
                    vreinterpretq_u32_s32(vabsq_s32(uu)),
                    vreinterpretq_u32_s32(vabsq_s32(vv)),
                ),
            );
            let t = vnegq_s32(uu);
            let green = vsubq_s32(yy, vshrq_n_s32::<1>(t));
            let red = vsubq_s32(vaddq_s32(t, green), vsubq_s32(vv, vshrq_n_s32::<1>(vv)));
            let blue = vaddq_s32(vv, red);
            let (first, last) = if reverse { (blue, red) } else { (red, blue) };
            let [first, green, last] = [first, green, last].map(|c| {
                let c = vshlq_s32(vshlq_s32(vaddq_s32(c, add), shift), post);
                vmovn_s32(vminq_s32(vmaxq_s32(c, zero), maximum))
            });
            (magnitude, [first, green, last])
        }
    };
    // The 8 pixels of `y`, `u` and `v` from `at`, as three channels of bytes,
    // with the OR of their magnitudes added to `bits`.
    let mut eight = |[yy, uu, vv]: [&[i32]; 3], at: usize| {
        let (m0, low) = convert(half(yy, at), half(uu, at), half(vv, at));
        let (m1, high) = convert(half(yy, at + 4), half(uu, at + 4), half(vv, at + 4));
        // SAFETY: NEON is part of the target.
        unsafe {
            bits = vorrq_u32(bits, vorrq_u32(m0, m1));
            [0, 1, 2].map(|c| vqmovun_s16(vcombine_s16(low[c], high[c])))
        }
    };
    // 16 pixels a step: one interleaving store of three full vectors.
    while done + 16 <= pixels {
        let (Some(yy), Some(uu), Some(vv), Some(target)) = (
            y.get(done..done + 16),
            u.get(done..done + 16),
            v.get(done..done + 16),
            out.get_mut(done * 3..done * 3 + 48),
        ) else {
            break;
        };
        let low = eight([yy, uu, vv], 0);
        let high = eight([yy, uu, vv], 8);
        // SAFETY: NEON is part of the target.
        let channels = unsafe {
            uint8x16x3_t(
                vcombine_u8(low[0], high[0]),
                vcombine_u8(low[1], high[1]),
                vcombine_u8(low[2], high[2]),
            )
        };
        // SAFETY: `target` has 48 bytes, which the interleaving store writes.
        unsafe { vst3q_u8(target.as_mut_ptr(), channels) };
        done += 16;
    }
    while done + 8 <= pixels {
        let (Some(yy), Some(uu), Some(vv), Some(target)) = (
            y.get(done..done + 8),
            u.get(done..done + 8),
            v.get(done..done + 8),
            out.get_mut(done * 3..done * 3 + 24),
        ) else {
            break;
        };
        let [first, green, last] = eight([yy, uu, vv], 0);
        // SAFETY: `target` has 24 bytes, which the interleaving store writes.
        unsafe { vst3_u8(target.as_mut_ptr(), uint8x8x3_t(first, green, last)) };
        done += 8;
    }
    let mut lanes = [0_u32; 4];
    // SAFETY: `lanes` has 4 values: one store.
    unsafe { vst1q_u32(lanes.as_mut_ptr(), bits) };
    (done, lanes.into_iter().fold(0, |a, b| a | b))
}
