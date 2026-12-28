//! The sample scale of a reduced-resolution decode (`native::reconstruct::rounding`), four
//! samples at a time: the same doubles, in the same order, as the scalar code.

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128"),
))]
use super::isa::Isa;
use crate::native::reconstruct::rounding::Factors;

/// Scales the first samples of `row` as [`Factors::level`] does, sample `i` by
/// `factors[columns[i]]`: as many as the vectors take. Returns how many.
///
/// Every column must be within `factors`.
#[cfg_attr(
    not(any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128"),
    )),
    allow(unused_variables, reason = "no kernel on this target")
)]
pub(crate) fn scale_levels(
    row: &mut [i32],
    columns: &[usize],
    factors: &[Factors],
    gain: f64,
) -> usize {
    let length = row.len().min(columns.len()) / 4 * 4;
    #[cfg(any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128"),
    ))]
    {
        let (samples, _) = row[..length].as_chunks_mut::<4>();
        let (columns, _) = columns[..length].as_chunks::<4>();
        match Isa::current() {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            isa if isa >= Isa::Avx2 && super::vector::Avx2::detect().is_some() => {
                // SAFETY: the processor has AVX2 (`Avx2::detect`).
                unsafe { x86::avx2(samples, columns, factors, gain) };
                return length;
            }
            #[cfg(target_arch = "aarch64")]
            Isa::Neon => {
                neon::neon(samples, columns, factors, gain);
                return length;
            }
            #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
            Isa::Simd128 => {
                wasm::simd128(samples, columns, factors, gain);
                return length;
            }
            _ => {}
        }
    }
    0
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    use crate::native::reconstruct::rounding::Factors;
    use crate::simd::vector::align_frame;

    #[target_feature(enable = "avx2")]
    pub(super) fn avx2(
        samples: &mut [[i32; 4]],
        columns: &[[usize; 4]],
        factors: &[Factors],
        gain: f64,
    ) {
        align_frame();
        let gain = _mm256_set1_pd(gain);
        for (samples, columns) in samples.iter_mut().zip(columns) {
            let [a, b, c, d] = columns.map(|column| &factors[column]);
            // SAFETY: `Factors` is two doubles in order (`repr(C)`): each load reads one.
            let (ac, bd) = unsafe {
                let pair = |factors: &Factors| core::ptr::from_ref(factors).cast::<f64>();
                (
                    _mm256_loadu2_m128d(pair(c), pair(a)),
                    _mm256_loadu2_m128d(pair(d), pair(b)),
                )
            };
            let offsets = _mm256_unpacklo_pd(ac, bd);
            let reciprocals = _mm256_unpackhi_pd(ac, bd);
            // SAFETY: `samples` has 4 values: one unaligned load.
            let levels = unsafe { _mm_loadu_si128(samples.as_ptr().cast()) };
            let product = _mm256_mul_pd(_mm256_cvtepi32_pd(levels), gain);
            let estimate = _mm256_mul_pd(_mm256_sub_pd(product, offsets), reciprocals);
            let floor = _mm256_cvttpd_epi32(_mm256_floor_pd(estimate));
            let zero = _mm_cmpeq_epi32(levels, _mm_setzero_si128());
            // SAFETY: `samples` has 4 values: one unaligned store.
            unsafe {
                _mm_storeu_si128(samples.as_mut_ptr().cast(), _mm_andnot_si128(zero, floor));
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod neon {
    use core::arch::aarch64::*;

    use crate::native::reconstruct::rounding::Factors;

    pub(super) fn neon(
        samples: &mut [[i32; 4]],
        columns: &[[usize; 4]],
        factors: &[Factors],
        gain: f64,
    ) {
        for (samples, columns) in samples.iter_mut().zip(columns) {
            for (samples, columns) in samples
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(columns.as_chunks::<2>().0)
            {
                let [a, b] = columns.map(|column| &factors[column]);
                // SAFETY: `Factors` is two doubles in order (`repr(C)`), and `samples` has 2
                // values; NEON is part of every aarch64 processor.
                unsafe {
                    let a = vld1q_f64(core::ptr::from_ref(a).cast());
                    let b = vld1q_f64(core::ptr::from_ref(b).cast());
                    let offsets = vzip1q_f64(a, b);
                    let reciprocals = vzip2q_f64(a, b);
                    let levels = vld1_s32(samples.as_ptr());
                    let product = vmulq_n_f64(vcvtq_f64_s64(vmovl_s32(levels)), gain);
                    let estimate = vmulq_f64(vsubq_f64(product, offsets), reciprocals);
                    // rounds down
                    let floor = vmovn_s64(vcvtmq_s64_f64(estimate));
                    vst1_s32(
                        samples.as_mut_ptr(),
                        vbic_s32(floor, vreinterpret_s32_u32(vceqz_s32(levels))),
                    );
                }
            }
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod wasm {
    use core::arch::wasm32::*;

    use crate::native::reconstruct::rounding::Factors;

    pub(super) fn simd128(
        samples: &mut [[i32; 4]],
        columns: &[[usize; 4]],
        factors: &[Factors],
        gain: f64,
    ) {
        let gain = f64x2_splat(gain);
        for (samples, columns) in samples.iter_mut().zip(columns) {
            for (samples, columns) in samples
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(columns.as_chunks::<2>().0)
            {
                let [a, b] = columns.map(|column| &factors[column]);
                // SAFETY: `Factors` is two doubles in order (`repr(C)`): each load reads one.
                let (a, b) = unsafe {
                    (
                        v128_load(core::ptr::from_ref(a).cast()),
                        v128_load(core::ptr::from_ref(b).cast()),
                    )
                };
                let offsets = i64x2_shuffle::<0, 2>(a, b);
                let reciprocals = i64x2_shuffle::<1, 3>(a, b);
                // SAFETY: `samples` has 2 values: one unaligned load of 8 bytes.
                let levels = unsafe { v128_load64_zero(samples.as_ptr().cast()) };
                let product = f64x2_mul(f64x2_convert_low_i32x4(levels), gain);
                let estimate = f64x2_mul(f64x2_sub(product, offsets), reciprocals);
                let floor = i32x4_trunc_sat_f64x2_zero(f64x2_floor(estimate));
                let scaled = v128_andnot(floor, i32x4_eq(levels, i32x4_splat(0)));
                // SAFETY: `samples` has 2 values: one unaligned store of 8 bytes.
                unsafe { v128_store64_lane::<0>(scaled, samples.as_mut_ptr().cast()) };
            }
        }
    }
}
