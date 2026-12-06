use super::TargetId;
use serde::{Deserialize, Serialize};
use texturecraft_core::Channel;

#[derive(Serialize, Deserialize)]
pub(super) struct ArchivedTarget<Operation> {
    pub(super) target: TargetId,
    pub(super) raster: Vec<(Option<Channel>, u64)>,
    pub(super) operations: Vec<Operation>,
}
