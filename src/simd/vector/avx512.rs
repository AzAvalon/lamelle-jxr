//! AVX-512: sixteen blocks a group. As [`super::Avx2`], an [`Avx512`] value is the proof that the
//! processor has F, BW, VL and VBMI, which makes its instructions sound to run.

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

use super::super::lanes::{Group, above};
use super::{row64, row64_mut};
use crate::native::reconstruct::lanes::Lane;

#[derive(Clone, Copy)]
pub(crate) struct Avx512(());

impl Avx512 {
    /// [`Group::load`] of the first `count` columns only (under 64), zeros for the rest.
    #[inline(always)]
    pub(crate) fn load_part(
        self,
        rows: [&[i32]; 4],
        x: usize,
        count: usize,
        bound: u32,
    ) -> Option<([V; 16], bool)> {
        let mut all = [V(
            // SAFETY: AVX-512 (`self`).
            unsafe { _mm512_setzero_si512() },
        ); 16];
        for (values, row) in all.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
            let row = row.get(x..x.checked_add(count)?)?;
            let mut parts = [values[0].0; 4];
            for (part, samples) in parts.iter_mut().zip(row.chunks(16)) {
                let mask = u16::MAX >> (16 - samples.len());
                // SAFETY: the mask keeps the load to the values `samples` has.
                *part = unsafe { _mm512_maskz_loadu_epi32(mask, samples.as_ptr()) };
            }
            *values = transpose_within(self, parts).map(V);
        }
        Some((all, within(&all, bound)))
    }

    /// Stores the first `count` columns of a group.
    #[inline(always)]
    pub(crate) fn store_part(
        self,
        rows: &mut [&mut [i32]; 4],
        x: usize,
        count: usize,
        v: &[V; 16],
    ) -> Option<()> {
        for (values, row) in v.as_chunks::<4>().0.iter().zip(rows) {
            let row = row.get_mut(x..x.checked_add(count)?)?;
            for (part, samples) in transpose_within(self, values.map(|v| v.0))
                .into_iter()
                .zip(row.chunks_mut(16))
            {
                let mask = u16::MAX >> (16 - samples.len());
                // SAFETY: the mask keeps the store to the values `samples` has.
                unsafe { _mm512_mask_storeu_epi32(samples.as_mut_ptr(), mask, part) };
            }
        }
        Some(())
    }

    /// The proof, where the processor has every extension: Ice Lake, Zen 4 and later.
    pub(crate) fn detect() -> Option<Self> {
        (std::is_x86_feature_detected!("avx512f")
            && std::is_x86_feature_detected!("avx512bw")
            && std::is_x86_feature_detected!("avx512vl")
            && std::is_x86_feature_detected!("avx512vbmi"))
        .then_some(Self(()))
    }
}

/// Sixteen 32-bit lanes; made only where an [`Avx512`] is.
#[derive(Clone, Copy)]
pub(crate) struct V(pub(crate) __m512i);

impl Lane for V {
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        // SAFETY: a `V` exists only on a processor with AVX-512 (`Avx512::detect`).
        Self(unsafe { _mm512_add_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm512_sub_epi32(self.0, other.0) })
    }
    #[inline(always)]
    fn add_const(self, value: i32) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm512_add_epi32(self.0, _mm512_set1_epi32(value)) })
    }
    #[inline(always)]
    fn shr(self, bits: u32) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm512_sra_epi32(self.0, _mm_cvtsi32_si128(bits.cast_signed())) })
    }
    #[inline(always)]
    fn mul3(self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm512_add_epi32(self.0, _mm512_add_epi32(self.0, self.0)) })
    }
    #[inline(always)]
    fn neg(self) -> Self {
        // SAFETY: as above.
        Self(unsafe { _mm512_sub_epi32(_mm512_setzero_si512(), self.0) })
    }
}

/// Transposes the 4 × 4 matrices of 32-bit values that each 128-bit lane of four vectors holds.
#[inline(always)]
pub(crate) fn transpose_within(_: Avx512, [a, b, c, d]: [__m512i; 4]) -> [__m512i; 4] {
    // SAFETY: AVX-512 (`Avx512`).
    unsafe {
        let ab0 = _mm512_unpacklo_epi32(a, b);
        let ab1 = _mm512_unpackhi_epi32(a, b);
        let cd0 = _mm512_unpacklo_epi32(c, d);
        let cd1 = _mm512_unpackhi_epi32(c, d);
        [
            _mm512_unpacklo_epi64(ab0, cd0),
            _mm512_unpackhi_epi64(ab0, cd0),
            _mm512_unpacklo_epi64(ab1, cd1),
            _mm512_unpackhi_epi64(ab1, cd1),
        ]
    }
}

/// Transposes the 4 × 4 matrix of the 128-bit lanes of four vectors.
#[inline(always)]
pub(crate) fn transpose_lanes(_: Avx512, [a, b, c, d]: [__m512i; 4]) -> [__m512i; 4] {
    // SAFETY: AVX-512 (`Avx512`).
    unsafe {
        let ab0 = _mm512_shuffle_i32x4::<0x88>(a, b);
        let ab1 = _mm512_shuffle_i32x4::<0xdd>(a, b);
        let cd0 = _mm512_shuffle_i32x4::<0x88>(c, d);
        let cd1 = _mm512_shuffle_i32x4::<0xdd>(c, d);
        [
            _mm512_shuffle_i32x4::<0x88>(ab0, cd0),
            _mm512_shuffle_i32x4::<0x88>(ab1, cd1),
            _mm512_shuffle_i32x4::<0xdd>(ab0, cd0),
            _mm512_shuffle_i32x4::<0xdd>(ab1, cd1),
        ]
    }
}

/// The four columns of a row of sixteen blocks, each 128-bit lane holding those of every fourth
/// block.
#[inline(always)]
fn load_row(token: Avx512, row: &[i32; 64]) -> [__m512i; 4] {
    let p = row.as_ptr().cast::<__m512i>();
    // SAFETY: `row` has 64 values: 4 unaligned loads of 16 within it; AVX-512 (`Avx512`).
    let a = unsafe { _mm512_loadu_si512(p) };
    // SAFETY: as above.
    let b = unsafe { _mm512_loadu_si512(p.add(1)) };
    // SAFETY: as above.
    let c = unsafe { _mm512_loadu_si512(p.add(2)) };
    // SAFETY: as above.
    let d = unsafe { _mm512_loadu_si512(p.add(3)) };
    transpose_within(token, [a, b, c, d])
}

#[inline(always)]
fn store_row(token: Avx512, row: &mut [i32; 64], columns: [__m512i; 4]) {
    let [a, b, c, d] = transpose_within(token, columns);
    let p = row.as_mut_ptr().cast::<__m512i>();
    // SAFETY: `row` has 64 values: 4 unaligned stores of 16 within it; AVX-512 (`Avx512`).
    unsafe { _mm512_storeu_si512(p, a) };
    // SAFETY: as above.
    unsafe { _mm512_storeu_si512(p.add(1), b) };
    // SAFETY: as above.
    unsafe { _mm512_storeu_si512(p.add(2), c) };
    // SAFETY: as above.
    unsafe { _mm512_storeu_si512(p.add(3), d) };
}

impl Group for Avx512 {
    type V = V;
    const WIDTH: usize = 64;

    #[inline(always)]
    fn load(self, rows: [&[i32]; 4], x: usize, bound: u32) -> Option<([V; 16], bool)> {
        let [a, b, c, d] = [
            load_row(self, row64(rows[0], x)?),
            load_row(self, row64(rows[1], x)?),
            load_row(self, row64(rows[2], x)?),
            load_row(self, row64(rows[3], x)?),
        ];
        let all = [
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ];
        let all = all.map(V);
        let within = within(&all, bound);
        Some((all, within))
    }

    #[inline(always)]
    fn store(self, rows: &mut [&mut [i32]; 4], x: usize, v: &[V; 16]) -> Option<()> {
        let [r0, r1, r2, r3] = rows;
        store_row(self, row64_mut(r0, x)?, [v[0].0, v[1].0, v[2].0, v[3].0]);
        store_row(self, row64_mut(r1, x)?, [v[4].0, v[5].0, v[6].0, v[7].0]);
        store_row(self, row64_mut(r2, x)?, [v[8].0, v[9].0, v[10].0, v[11].0]);
        store_row(
            self,
            row64_mut(r3, x)?,
            [v[12].0, v[13].0, v[14].0, v[15].0],
        );
        Some(())
    }
}

/// Whether every magnitude is within `bound`, a power of two.
#[inline(always)]
fn within(values: &[V; 16], bound: u32) -> bool {
    // SAFETY: a `V` exists only on a processor with AVX-512 (`Avx512::detect`).
    unsafe {
        let bits = values.iter().fold(_mm512_setzero_si512(), |bits, v| {
            _mm512_or_si512(bits, _mm512_xor_si512(v.0, _mm512_srai_epi32::<31>(v.0)))
        });
        _mm512_test_epi32_mask(bits, _mm512_set1_epi32(above(bound))) == 0
    }
}
