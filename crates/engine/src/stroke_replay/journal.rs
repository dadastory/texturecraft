use super::{RecordedMesh, RecordedTarget};
use std::collections::BTreeMap;
use texturecraft_compose::PaintTarget;

#[derive(Clone, Debug, Default)]
pub(super) struct Journal {
    pub(super) targets: BTreeMap<PaintTarget, RecordedTarget>,
    pub(super) world_mesh: Option<RecordedMesh>,
}
