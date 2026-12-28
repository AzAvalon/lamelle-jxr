//! The sample scales shared by every decoder of the process.
//!
//! Measuring a probe runs eight flat images through the forward and the reduced transforms,
//! which for a small image costs several times its decode. The offsets of the scale come from
//! the rounding of each of those stages, so the pictures have no simple closed form. They
//! depend on the probe's geometry, the resolution and the instruction set only, never on the
//! samples of a file, so a decoder can take those another decoder measured.
//!
//! The cache holds a fixed number of small entries, at most 640 KiB of pictures whatever is
//! decoded. No decoder ever waits for it: where another thread holds its lock, the pictures are
//! measured again. A process forked while the lock was held goes on the same way.

use std::sync::{Arc, Mutex};

use crate::types::DecodeScale;

use super::{ReconstructionConfig, sample_scale::FlatPictures};

/// Entries of the cache.
const SHARED_PROBES: usize = 16;

/// Most bytes of one entry's pictures: probes of up to five macroblocks square fit, which are
/// those of images of one tile. Larger pictures stay with their decoder.
const SHARED_ENTRY_BYTES: usize = 40 * 1024;

/// The pictures of one probe at one reduced resolution, on one instruction set.
struct Entry {
    isa: &'static str,
    config: ReconstructionConfig,
    resolution: DecodeScale,
    pictures: Arc<FlatPictures>,
}

impl Entry {
    fn is_of(&self, isa: &str, config: &ReconstructionConfig, resolution: DecodeScale) -> bool {
        self.config == *config && self.resolution == resolution && self.isa == isa
    }
}

/// Pictures of the last probes measured by any decoder, the latest first.
pub(super) struct SharedPictures(Mutex<Vec<Entry>>);

/// The cache of this process.
pub(super) static SHARED: SharedPictures = SharedPictures::new();

impl SharedPictures {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The pictures kept for the probe geometry `config` at `resolution`.
    pub(super) fn find(
        &self,
        config: &ReconstructionConfig,
        resolution: DecodeScale,
    ) -> Option<Arc<FlatPictures>> {
        let isa = crate::simd_level();
        let entries = self.0.try_lock().ok()?;
        entries
            .iter()
            .find(|entry| entry.is_of(isa, config, resolution))
            .map(|entry| Arc::clone(&entry.pictures))
    }

    /// Keeps `pictures` for other decoders, if they are small enough, and lets the oldest entry
    /// go when the cache is full. Where another decoder kept the same ones in the meantime, as
    /// after a held lock, nothing changes: a second entry would push out another geometry.
    pub(super) fn keep(
        &self,
        config: &ReconstructionConfig,
        resolution: DecodeScale,
        pictures: &Arc<FlatPictures>,
    ) {
        if pictures.retained_bytes() > SHARED_ENTRY_BYTES {
            return;
        }
        let entry = Entry {
            isa: crate::simd_level(),
            config: config.clone(),
            resolution,
            pictures: Arc::clone(pictures),
        };
        if let Ok(mut entries) = self.0.try_lock()
            && !entries
                .iter()
                .any(|held| held.is_of(entry.isa, config, resolution))
        {
            entries.truncate(SHARED_PROBES - 1);
            entries.insert(0, entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{SHARED_ENTRY_BYTES, SHARED_PROBES, SharedPictures};
    use crate::native::reconstruct::{
        ReconstructionConfig, TilePartition, sample_scale::FlatPictures,
    };
    use crate::types::{DecodeScale, OverlapMode};

    /// The geometry of a row of `macroblocks`.
    fn geometry(macroblocks: u32) -> ReconstructionConfig {
        ReconstructionConfig {
            macroblock_origin_x: 0,
            macroblock_origin_y: 0,
            macroblocks_x: macroblocks,
            macroblocks_y: 1,
            block_columns: 4,
            block_rows: 4,
            scale_after_first_transform: false,
            overlap: OverlapMode::One,
            tiles: TilePartition {
                column_boundaries: vec![0, macroblocks],
                row_boundaries: vec![0, 1],
                hard_boundaries: false,
            },
        }
    }

    fn pictures(samples: usize) -> Arc<FlatPictures> {
        Arc::new(FlatPictures::with_samples(samples))
    }

    #[test]
    fn an_entry_is_found_by_its_geometry_and_resolution() {
        let shared = SharedPictures::new();
        let kept = pictures(1);
        shared.keep(&geometry(1), DecodeScale::Quarter, &kept);
        let found = shared.find(&geometry(1), DecodeScale::Quarter).unwrap();
        assert!(Arc::ptr_eq(&found, &kept));
        assert!(shared.find(&geometry(1), DecodeScale::Sixteenth).is_none());
        assert!(shared.find(&geometry(2), DecodeScale::Quarter).is_none());
    }

    #[test]
    fn pictures_measured_twice_take_one_entry() {
        let shared = SharedPictures::new();
        shared.keep(&geometry(1), DecodeScale::Quarter, &pictures(1));
        for _ in 0..SHARED_PROBES {
            shared.keep(&geometry(2), DecodeScale::Quarter, &pictures(1));
        }
        assert_eq!(shared.0.lock().unwrap().len(), 2);
        assert!(shared.find(&geometry(1), DecodeScale::Quarter).is_some());
    }

    #[test]
    fn the_cache_holds_640_kib_at_most() {
        let shared = SharedPictures::new();
        let samples = SHARED_ENTRY_BYTES / pictures(1).retained_bytes();
        for macroblocks in 1..=2 * SHARED_PROBES as u32 {
            shared.keep(
                &geometry(macroblocks),
                DecodeScale::Quarter,
                &pictures(samples),
            );
        }
        // too large an entry is not kept
        shared.keep(&geometry(100), DecodeScale::Quarter, &pictures(samples + 1));
        assert!(shared.find(&geometry(100), DecodeScale::Quarter).is_none());
        // the first ones went
        assert!(shared.find(&geometry(1), DecodeScale::Quarter).is_none());
        let entries = shared.0.lock().unwrap();
        assert_eq!(entries.len(), SHARED_PROBES);
        let bytes: usize = entries
            .iter()
            .map(|entry| entry.pictures.retained_bytes())
            .sum();
        assert!(bytes <= 640 * 1024, "{bytes} bytes");
    }

    #[test]
    fn a_held_lock_is_a_miss_and_not_a_wait() {
        let shared = SharedPictures::new();
        shared.keep(&geometry(1), DecodeScale::Quarter, &pictures(1));
        let guard = shared.0.lock().unwrap();
        assert!(shared.find(&geometry(1), DecodeScale::Quarter).is_none());
        shared.keep(&geometry(1), DecodeScale::Sixteenth, &pictures(1));
        assert_eq!(guard.len(), 1);
    }
}
