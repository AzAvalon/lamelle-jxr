//! The sample scales a workspace keeps from one decode to the next.

use std::sync::Arc;

use crate::types::DecodeScale;

use super::{
    ReconstructionConfig, ReconstructionError,
    sample_scale::{FlatPictures, Probe},
    shared_pictures::SHARED,
};

/// Probes whose pictures a workspace keeps: components whose regions are five macroblocks or
/// more along each axis share one, but every other size of a small image has its own, at each
/// scale.
const HELD_PROBES: usize = 8;

/// Most bytes of pictures a workspace keeps, so that eight large probes are not kept at once.
/// Four of the largest, of fifteen macroblocks square, fit, and so do eight of the usual ones,
/// of up to five macroblocks square.
const HELD_BYTES: usize = 640 * 1024;

/// The pictures of one probe at one reduced resolution.
#[derive(Debug)]
struct Held {
    config: ReconstructionConfig,
    resolution: DecodeScale,
    pictures: Arc<FlatPictures>,
}

/// The pictures of the last probes measured, the latest first, by probe geometry and reduced
/// resolution: the scale of any component of the same probe.
#[derive(Debug, Default)]
pub(super) struct HeldPictures(Vec<Held>);

impl HeldPictures {
    /// Bytes of storage held, by capacity.
    pub(super) fn retained_bytes(&self) -> usize {
        self.0
            .iter()
            .fold(self.0.capacity() * size_of::<Held>(), |sum, held| {
                sum.saturating_add(held.pictures.retained_bytes())
            })
    }

    /// The pictures kept, the latest first.
    #[cfg(test)]
    pub(super) fn pictures(&self) -> impl Iterator<Item = &FlatPictures> {
        self.0.iter().map(|held| &*held.pictures)
    }

    /// The pictures of `probe` at `resolution`: those kept here, else those another decoder
    /// shared, else those `measure` returns, which are kept for the next component.
    pub(super) fn get_or_measure(
        &mut self,
        probe: &Probe,
        resolution: DecodeScale,
        measure: impl FnOnce() -> Result<FlatPictures, ReconstructionError>,
    ) -> Result<&FlatPictures, ReconstructionError> {
        let held = self
            .0
            .iter()
            .position(|held| held.config == probe.config && held.resolution == resolution);
        let index = match held {
            Some(index) => index,
            None => {
                let pictures = match SHARED.find(&probe.config, resolution) {
                    Some(pictures) => pictures,
                    None => {
                        let pictures = Arc::new(measure()?);
                        SHARED.keep(&probe.config, resolution, &pictures);
                        pictures
                    }
                };
                self.keep(Held {
                    config: probe.config.clone(),
                    resolution,
                    pictures,
                });
                0
            }
        };
        Ok(&self.0[index].pictures)
    }

    /// Keeps `held` in front, and lets the oldest go beyond [`HELD_PROBES`] or [`HELD_BYTES`].
    fn keep(&mut self, held: Held) {
        self.0.truncate(HELD_PROBES - 1);
        self.0.insert(0, held);
        let mut bytes = 0_usize;
        let within = self
            .0
            .iter()
            .take_while(|held| {
                bytes = bytes.saturating_add(held.pictures.retained_bytes());
                bytes <= HELD_BYTES
            })
            .count();
        self.0.truncate(within.max(1));
    }
}

#[cfg(test)]
mod tests {
    use super::HeldPictures;
    use crate::native::{
        CpuCapabilities,
        reconstruct::{
            LowMacroblock, ReconstructionConfig, TilePartition,
            pipeline::{ReconstructionPipelineWorkspace, reconstruct_reduced_with_cpu},
            sample_scale::{FlatPictures, Probe},
        },
    };
    use crate::types::{BandPresence, DecodeScale, OverlapMode, QuantizerSet};

    /// A workspace after a decode at 1/4 of four components, one of each overlap and scaling,
    /// for each of `images`: the tile boundaries, in macroblocks, the same across and down.
    fn after(images: &[&[u32]]) -> ReconstructionPipelineWorkspace {
        let macroblock = LowMacroblock {
            dc_low_pass: [0; 16],
            quantizers: QuantizerSet {
                dc: 1,
                low_pass: 1,
                high_pass: 1,
            },
            bands: BandPresence::All,
        };
        let mut workspace = ReconstructionPipelineWorkspace::default();
        for &boundaries in images {
            let extent = boundaries[boundaries.len() - 1];
            for overlap in [OverlapMode::One, OverlapMode::Two] {
                for scale_after_first_transform in [false, true] {
                    let config = ReconstructionConfig {
                        macroblock_origin_x: 0,
                        macroblock_origin_y: 0,
                        macroblocks_x: extent,
                        macroblocks_y: extent,
                        block_columns: 4,
                        block_rows: 4,
                        scale_after_first_transform,
                        overlap,
                        tiles: TilePartition {
                            column_boundaries: boundaries.to_vec(),
                            row_boundaries: boundaries.to_vec(),
                            hard_boundaries: true,
                        },
                    };
                    reconstruct_reduced_with_cpu(
                        &vec![macroblock; (extent * extent) as usize],
                        &config,
                        DecodeScale::Quarter,
                        CpuCapabilities::detect(),
                        &mut workspace,
                    )
                    .unwrap();
                }
            }
        }
        workspace
    }

    #[test]
    #[cfg_attr(miri, ignore = "measures many pictures")]
    fn eight_usual_probes_are_kept() {
        assert_eq!(after(&[&[0, 5], &[0, 4]]).held_pictures().0.len(), 8);
        let more = after(&[&[0, 5], &[0, 4], &[0, 3]]);
        assert_eq!(more.held_pictures().0.len(), 8);
    }

    #[test]
    #[cfg_attr(miri, ignore = "measures many pictures")]
    fn four_of_the_largest_probes_are_kept_in_640_kib() {
        // regions of every extent that a probe tells apart, in two orders: eight probes
        let workspace = after(&[&[0, 5, 9, 12, 14, 15], &[0, 1, 3, 6, 10, 15]]);
        let held = &workspace.held_pictures().0;
        assert_eq!(held[0].config.macroblocks_x, 15);
        assert!(held.len() >= 4, "{} kept", held.len());
        let bytes: usize = held.iter().map(|held| held.pictures.retained_bytes()).sum();
        assert!(bytes <= 640 * 1024, "{bytes} bytes");
        assert!(workspace.retained_bytes() >= bytes);
    }

    #[test]
    fn a_decoder_takes_the_pictures_another_measured() {
        let config = ReconstructionConfig {
            macroblock_origin_x: 0,
            macroblock_origin_y: 0,
            macroblocks_x: 1,
            macroblocks_y: 1,
            block_columns: 4,
            block_rows: 4,
            scale_after_first_transform: false,
            overlap: OverlapMode::One,
            tiles: TilePartition {
                column_boundaries: vec![0, 1],
                row_boundaries: vec![0, 1],
                hard_boundaries: false,
            },
        };
        let mut probe = Probe::new(&config, (4, 4)).unwrap();
        // where no probe starts, so that no decode of another test takes these pictures
        probe.config.macroblock_origin_x = 1;
        let measured = || {
            let mut measured = false;
            HeldPictures::default()
                .get_or_measure(&probe, DecodeScale::Quarter, || {
                    measured = true;
                    Ok(FlatPictures::with_samples(1))
                })
                .unwrap();
            measured
        };
        // where the tests are threads of one process, another may hold the lock now and then
        let shared = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(1));
            measured();
            !measured()
        });
        assert!(shared);
    }
}
