//! The quotient of the sample scale in double precision, exact without a correction.
//!
//! A sample of level `c` under the terms `(divisor, bias)` is the floor of `n / divisor`, with
//! `n = c * gain - bias`, and zero for `c == 0`. The floor of `n / divisor` is that of
//! `(n + 1/2) / divisor`, which is at least `1 / (2 * divisor)` away from every integer. Within
//! the bounds [`Factors::new`] checks:
//!
//! - `c * gain` is below 2^49 and `bias - 1/2` below 2^48, so both, and their difference
//!   `n + 1/2`, are exact in a double;
//! - the reciprocal of the divisor, which is exact in a double, and its product with
//!   `n + 1/2` are each rounded once, by `2^-53` of their value at most. `|n + 1/2|` is below
//!   2^50, so the estimate is off the true quotient by less than `1 / (4 * divisor)`, half of
//!   that distance.
//!
//! The estimate therefore lies on the same side of every integer as the true quotient, and
//! has the same floor.

/// Levels whose magnitude is below this bound are scaled by the factors. Larger ones, which no
/// image of 8 or 16 bits holds, take the checked integer path.
pub(crate) const LEVEL_BOUND: u32 = 1 << 26;

/// Exclusive bound of the gain.
const GAIN_BOUND: i64 = 1 << 23;

/// Exclusive bound of the magnitude of a bias.
const BIAS_BOUND: u64 = 1 << 48;

/// Exclusive bound of a divisor.
const DIVISOR_BOUND: i64 = 1 << 50;

/// What one sample of a probe's picture does to a level: what is taken from the level times the
/// gain, then what the difference is multiplied by.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub(crate) struct Factors {
    /// `bias - 1/2`.
    pub(crate) offset: f64,
    /// `1 / divisor`, rounded to nearest.
    pub(crate) reciprocal: f64,
}

impl Factors {
    /// The factors of the terms `divisor` and `bias` under `gain`, where they give the floor
    /// of the quotient for every level below [`LEVEL_BOUND`] and that floor fits `i32`.
    pub(crate) fn new(gain: i64, divisor: i64, bias: i64) -> Option<Self> {
        // Without SSE2, 32-bit x86 computes in x87 registers, which round twice.
        if cfg!(all(target_arch = "x86", not(target_feature = "sse2"))) {
            return None;
        }
        if !(1..GAIN_BOUND).contains(&gain)
            || !(1..DIVISOR_BOUND).contains(&divisor)
            || bias.unsigned_abs() >= BIAS_BOUND
        {
            return None;
        }
        let numerator = u64::from(LEVEL_BOUND) * gain.unsigned_abs() + bias.unsigned_abs();
        if numerator / divisor.unsigned_abs() >= u64::from(i32::MAX.unsigned_abs()) - 1 {
            return None;
        }
        Some(Self {
            offset: bias as f64 - 0.5,
            reciprocal: 1.0 / divisor as f64,
        })
    }

    /// The sample of `level`, of a magnitude below [`LEVEL_BOUND`] (or `-LEVEL_BOUND`).
    #[inline]
    pub(crate) fn level(self, level: i32, gain: f64) -> i32 {
        let estimate = (f64::from(level) * gain - self.offset) * self.reciprocal;
        // the floor of an estimate within `i32`, without a call where there is no instruction
        // that rounds down
        let towards_zero = estimate as i32;
        let floor = towards_zero - i32::from(f64::from(towards_zero) > estimate);
        if level == 0 { 0 } else { floor }
    }
}

/// Whether every one of `levels` is within the bound of the factors.
pub(super) fn within_bound(levels: &[i32]) -> bool {
    let magnitudes = levels
        .iter()
        .fold(0, |seen, &level| seen | (level ^ (level >> 31)));
    magnitudes.unsigned_abs() < LEVEL_BOUND
}

/// Scales `row`, whose levels are [`within_bound`], in place: sample `i` by the factors
/// `factors[columns[i]]`. On vectors where the processor has them.
pub(crate) fn scale_row(row: &mut [i32], columns: &[usize], factors: &[Factors], gain: f64) {
    #[cfg(feature = "simd")]
    let done = crate::simd::scale_levels(row, columns, factors, gain);
    #[cfg(not(feature = "simd"))]
    let done = 0;
    for (sample, &column) in row[done..].iter_mut().zip(&columns[done..]) {
        *sample = factors[column].level(*sample, gain);
    }
}

#[cfg(test)]
mod tests {
    use super::{Factors, LEVEL_BOUND, within_bound};

    #[test]
    fn terms_outside_the_proof_are_refused() {
        assert!(Factors::new(4_194_464, 4_194_400, -2_097_200).is_some());
        assert!(Factors::new(0, 1, 0).is_none());
        assert!(Factors::new(1 << 23, 1, 0).is_none());
        assert!(Factors::new(1, 0, 0).is_none());
        assert!(Factors::new(1, 1 << 50, 0).is_none());
        assert!(Factors::new(1, 1, 1 << 48).is_none());
        assert!(Factors::new(1, 1, -(1 << 48)).is_none());
        // quotients beyond `i32`
        assert!(Factors::new(4_194_464, 1, 0).is_none());
        // a gain and a bias at their bounds, with a divisor that keeps the quotients within `i32`
        let divisor = 1 << 30;
        assert!(Factors::new((1 << 23) - 1, divisor, (1 << 48) - 1).is_some());
        assert!(Factors::new((1 << 23) - 1, divisor, 1 - (1 << 48)).is_some());
        assert!(Factors::new(1 << 23, divisor, 0).is_none());
        assert!(Factors::new(1, divisor, 1 << 48).is_none());
        assert!(Factors::new(1, divisor, -(1 << 48)).is_none());
    }

    /// The numerator is 14,248 times the divisor: without the half, its product with the
    /// rounded reciprocal is just below that.
    #[test]
    fn a_whole_quotient_is_not_rounded_below_itself() {
        let factors = Factors::new(4_194_464, 11_479_392, 17_329_856).unwrap();
        assert_eq!(factors.level(38_998, 4_194_464.0), 14_248);
    }

    #[test]
    fn a_level_at_the_bound_is_outside_it() {
        let bound = LEVEL_BOUND.cast_signed();
        assert!(within_bound(&[]));
        assert!(within_bound(&[0, bound - 1, -bound]));
        assert!(!within_bound(&[0, bound]));
        assert!(!within_bound(&[-bound - 1, 0]));
        assert!(!within_bound(&[i32::MIN]));
    }
}
