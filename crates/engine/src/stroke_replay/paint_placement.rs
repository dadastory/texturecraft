use serde::{Deserialize, Serialize};

use super::{RecordedUvDab, UvSample, WorldPaint, valid_sample};

/// The first archive version stored UV samples directly on the operation.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum PaintPlacement {
    Uv {
        samples: Vec<UvSample>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dabs: Option<Vec<RecordedUvDab>>,
    },
    World {
        world: WorldPaint,
    },
}

impl PaintPlacement {
    pub(super) fn world_material(&self) -> Option<usize> {
        match self {
            Self::World { world } => Some(world.material),
            Self::Uv { .. } => None,
        }
    }

    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Uv { samples, dabs } => {
                !samples.is_empty()
                    && samples.iter().copied().all(valid_sample)
                    && dabs.as_ref().is_none_or(|dabs| !dabs.is_empty() && dabs.iter().all(RecordedUvDab::valid))
            }
            Self::World { world } => world.valid(),
        }
    }
}
