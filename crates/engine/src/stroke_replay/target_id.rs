use serde::{Deserialize, Serialize};
use texturecraft_compose::PaintTarget;
use texturecraft_core::LayerId;

/// The paint target as an explicit archive key.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) enum TargetId {
    Layer(LayerId),
    Mask(LayerId),
}

impl From<TargetId> for PaintTarget {
    fn from(target: TargetId) -> Self {
        match target {
            TargetId::Layer(id) => Self::Layer(id),
            TargetId::Mask(id) => Self::Mask(id),
        }
    }
}

impl From<PaintTarget> for TargetId {
    fn from(target: PaintTarget) -> Self {
        match target {
            PaintTarget::Layer(id) => Self::Layer(id),
            PaintTarget::Mask(id) => Self::Mask(id),
        }
    }
}
