use std::sync::{Arc, atomic::Ordering::Relaxed};

use texturecraft_bake::Progress;
use texturecraft_compose::{PaintTarget, PixelStore};
use texturecraft_core::Channel;
use texturecraft_geom::UvGBuffer;

use crate::{EngineError, Result};

use super::{RecordedPaint, ReplayScene, StrokeReplays};

/// Progress interval reserved for paint replay, in ten-thousandths of the resize.
const REPLAY_PROGRESS_START: u32 = 3_000;
const REPLAY_PROGRESS_LENGTH: u32 = 6_000;

#[derive(Default)]
pub(crate) struct ResizeReplays {
    pub(super) replay: Vec<(PaintTarget, Arc<Vec<Arc<RecordedPaint>>>)>,
}

impl ResizeReplays {
    pub(crate) fn is_empty(&self) -> bool {
        self.replay.is_empty()
    }

    pub(crate) fn remove_rasters(&self, pixels: &mut PixelStore) {
        for (target, _) in &self.replay {
            match *target {
                PaintTarget::Layer(id) => {
                    for channel in Channel::ALL {
                        pixels.layers.remove(&(id, channel));
                    }
                }
                PaintTarget::Mask(id) => {
                    pixels.masks.remove(&id);
                }
            }
        }
    }

    pub(crate) fn run(
        self,
        pixels: &mut PixelStore,
        replays: &mut StrokeReplays,
        gbuf: &Arc<UvGBuffer>,
        scene: &ReplayScene<'_>,
        progress: &Progress,
    ) -> Result<usize> {
        let total_operations: usize = self.replay.iter().map(|(_, operations)| operations.len()).sum();
        let mut completed = 0usize;
        let mut visibility = None;
        for (target, operations) in self.replay {
            for operation in operations.iter() {
                if progress.cancel.load(Relaxed) {
                    return Err(EngineError::Other("Texture set resize was cancelled".into()));
                }

                operation.replay(target, pixels, gbuf, scene, &mut visibility, progress)?;
                completed += 1;
                let replay_progress = (completed as u64 * u64::from(REPLAY_PROGRESS_LENGTH) / total_operations as u64) as u32;
                progress.done.store(REPLAY_PROGRESS_START + replay_progress, Relaxed);
            }

            replays.finish_replay(target, pixels);
        }

        Ok(completed)
    }
}
