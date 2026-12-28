//! Vector kernels: the only code of the crate with `unsafe` (feature `simd`). They give the values
//! of the scalar code, which stays the reference and the fallback.
//!
//! The transform and overlap kernels of jxr 0.5.3 were written over `fearless_simd`; here they
//! are the same lifting steps (`crate::native::reconstruct::lanes`) on `core::arch` vectors:
//! SSE2 and NEON (four blocks a vector), AVX2 (eight), AVX-512 (sixteen, feature `avx512`),
//! WebAssembly `simd128` (four).
// On a target without vector kernels the dispatch always picks the scalar code.
#![cfg_attr(
    not(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64",
        all(target_arch = "wasm32", target_feature = "simd128"),
    )),
    allow(dead_code, unused_variables, unused_imports)
)]

mod color;
mod isa;
mod lanes;
mod level;
mod low;
mod macroblock;
mod pack;
mod vector;

pub(crate) use color::{Scale8, yuv_rgb8};
pub(crate) use isa::Isa;
#[cfg(feature = "fuzzing")]
pub(crate) use isa::{available as available_isas, with as with_isa};
pub(crate) use lanes::filter_band;
pub(crate) use level::scale_levels;
pub(crate) use low::inverse_low;
pub(crate) use macroblock::{inverse_macroblock, transforms_macroblocks};
pub(crate) use pack::pack_u8;

#[cfg(test)]
mod tests;
