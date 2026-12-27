//! The instruction set the kernels use: the best the processor has, chosen once, at most what
//! `LAMELLE_JXR_SIMD` allows, for tests: `scalar` on any processor, `sse2` on one with AVX2,
//! `avx2` on one with AVX-512 (feature `avx512`). Any other value leaves the best.

use std::sync::OnceLock;

/// Ordered from the least to the most capable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Isa {
    Scalar,
    Sse2,
    Avx2,
    /// AVX2, and AVX-512 where a kernel has it (F, BW, VL and VBMI: Ice Lake, Zen 4 and later,
    /// which leaves out the processors that lower their clock the most).
    #[cfg(feature = "avx512")]
    Avx512,
    Neon,
    Simd128,
}

impl Isa {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "scalar" => Self::Scalar,
            "sse2" => Self::Sse2,
            "avx2" => Self::Avx2,
            #[cfg(feature = "avx512")]
            "avx512" => Self::Avx512,
            "neon" => Self::Neon,
            "simd128" => Self::Simd128,
            _ => return None,
        })
    }

    /// The value of `LAMELLE_JXR_SIMD` for it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Sse2 => "sse2",
            Self::Avx2 => "avx2",
            #[cfg(feature = "avx512")]
            Self::Avx512 => "avx512",
            Self::Neon => "neon",
            Self::Simd128 => "simd128",
        }
    }

    /// The best that the processor has.
    fn best() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if std::is_x86_feature_detected!("avx2") {
            #[cfg(feature = "avx512")]
            if super::vector::Avx512::detect().is_some() {
                return Self::Avx512;
            }
            return Self::Avx2;
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        return Self::Sse2;
        #[cfg(target_arch = "aarch64")]
        return Self::Neon;
        #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
        return Self::Simd128;
        #[allow(unreachable_code, reason = "reached on targets without vector kernels")]
        Self::Scalar
    }

    /// Whether a processor whose best is `best` can run `self` instead: `scalar` anywhere, an
    /// earlier x86 set below a later one. Another family is no cap (the order of the variants is
    /// not an order across families: `sse2` is below `neon`).
    fn caps(self, best: Self) -> bool {
        self == Self::Scalar || self == best || (self < best && best < Self::Neon)
    }

    pub(crate) fn current() -> Self {
        #[cfg(any(test, feature = "fuzzing"))]
        if let Some(isa) = OVERRIDE.get() {
            return isa.min(Self::detected());
        }
        Self::detected()
    }

    /// The instruction set of this process, chosen once.
    fn detected() -> Self {
        static CURRENT: OnceLock<Isa> = OnceLock::new();
        *CURRENT.get_or_init(|| {
            let best = Self::best();
            let cap = std::env::var("LAMELLE_JXR_SIMD").ok();
            match cap.as_deref().and_then(Self::named) {
                Some(cap) if cap.caps(best) => cap,
                _ => best,
            }
        })
    }
}

#[cfg(any(test, feature = "fuzzing"))]
std::thread_local! {
    /// For the fuzz targets: the instruction set of this thread, at most the processor's.
    static OVERRIDE: core::cell::Cell<Option<Isa>> = const { core::cell::Cell::new(None) };
}

#[cfg(any(test, feature = "fuzzing"))]
/// For the fuzz targets: every instruction set this processor runs, by name.
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn available() -> Vec<&'static str> {
    let best = Isa::detected();
    [
        Isa::Scalar,
        Isa::Sse2,
        Isa::Avx2,
        #[cfg(feature = "avx512")]
        Isa::Avx512,
        Isa::Neon,
        Isa::Simd128,
    ]
    .into_iter()
    .filter(|isa| isa.caps(best))
    .map(Isa::name)
    .collect()
}

/// For the fuzz targets: runs `run` with the instruction set `name` on this thread.
#[cfg(any(test, feature = "fuzzing"))]
pub(crate) fn with<T>(name: &str, run: impl FnOnce() -> T) -> T {
    OVERRIDE.set(Isa::named(name));
    let result = run();
    OVERRIDE.set(None);
    result
}

#[cfg(all(
    test,
    not(feature = "avx512"),
    any(target_arch = "x86", target_arch = "x86_64")
))]
mod tests {
    use super::Isa;

    #[test]
    fn avx2_is_the_best_without_the_avx512_feature() {
        if std::is_x86_feature_detected!("avx2") {
            assert_eq!(Isa::best(), Isa::Avx2);
        }
        assert_eq!(Isa::named("avx512"), None);
    }
}
