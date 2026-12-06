use std::sync::Arc;

use serde::{Deserialize, Serialize};
use texturecraft_paint::BrushSettings;

use super::{super::ArchivedTarget, packed_paint::PackedPaint};
use crate::stroke_view::StrokeView;

/// The JSON part of a packed archive: the brushes and views the operations name, and the operations.
#[derive(Serialize, Deserialize)]
pub(crate) struct PackedArchive {
    pub(crate) version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) world_mesh: Option<u64>,
    pub(crate) brushes: Vec<Arc<BrushSettings>>,
    pub(crate) views: Vec<Arc<StrokeView>>,
    pub(crate) targets: Vec<ArchivedTarget<PackedPaint>>,
}
