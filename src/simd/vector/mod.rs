//! The vectors of each instruction set: the lanes of the block operators ([`super::lanes`]) and
//! the 8-bit output stores ([`super::pack`]).

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use core::{hint::black_box, mem::MaybeUninit};

// In the backends, one `unsafe` block is one vector operation: the precondition of every call in
// it is the same, that the processor has the instruction set, which the module's `cfg` (or the
// `Avx2` or `Avx512` value) guarantees. Loads and stores, which also need their bounds, are blocks
// of their own.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod avx2;
#[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod avx512;
#[cfg(target_arch = "aarch64")]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod neon;
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod sse2;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[allow(clippy::multiple_unsafe_ops_per_block)]
mod wasm;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub(crate) use avx2::{Avx2, V as V8, transpose as transpose8_within};
#[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
pub(crate) use avx512::{Avx512, V as V16, transpose_lanes, transpose_within};
#[cfg(target_arch = "aarch64")]
pub(crate) use neon::Neon;
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
pub(crate) use sse2::Sse2;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
pub(crate) use wasm::Wasm;

/// Aligns the stack frame of the AVX2 or AVX-512 function that calls it to 64 bytes, a cache line.
/// The compiler keeps there the vectors it has no register for, and by itself aligns the frame to
/// 16 bytes only: such a vector may then cross a page, which costs many cycles at each access.
/// Where it lands depends on what the callers and the libraries put on the stack, so the same code
/// is fast in one program and slow in another. `make check-stack` checks the frames.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[inline(always)]
pub(crate) fn align_frame() {
    #[repr(align(64))]
    struct Line(MaybeUninit<[u8; 64]>);
    // The compiler must give the place to `black_box`, so it aligns the frame.
    black_box(&Line(MaybeUninit::uninit()).0);
}

/// The sixteen samples of a row of a group of four blocks, from column `x`.
#[inline(always)]
pub(super) fn row16(row: &[i32], x: usize) -> Option<&[i32; 16]> {
    row.get(x..x.checked_add(16)?)?.try_into().ok()
}

/// [`row16`], to write.
#[inline(always)]
pub(super) fn row16_mut(row: &mut [i32], x: usize) -> Option<&mut [i32; 16]> {
    row.get_mut(x..x.checked_add(16)?)?.try_into().ok()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// The thirty-two samples of a row of a group of eight blocks, from column `x`.
#[inline(always)]
pub(super) fn row32(row: &[i32], x: usize) -> Option<&[i32; 32]> {
    row.get(x..x.checked_add(32)?)?.try_into().ok()
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// [`row32`], to write.
#[inline(always)]
pub(super) fn row32_mut(row: &mut [i32], x: usize) -> Option<&mut [i32; 32]> {
    row.get_mut(x..x.checked_add(32)?)?.try_into().ok()
}

#[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
/// The sixty-four samples of a row of a group of sixteen blocks, from column `x`.
#[inline(always)]
pub(super) fn row64(row: &[i32], x: usize) -> Option<&[i32; 64]> {
    row.get(x..x.checked_add(64)?)?.try_into().ok()
}

#[cfg(all(feature = "avx512", any(target_arch = "x86", target_arch = "x86_64")))]
/// [`row64`], to write.
#[inline(always)]
pub(super) fn row64_mut(row: &mut [i32], x: usize) -> Option<&mut [i32; 64]> {
    row.get_mut(x..x.checked_add(64)?)?.try_into().ok()
}
