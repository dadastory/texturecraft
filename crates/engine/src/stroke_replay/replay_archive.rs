use super::ArchivedTarget;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct ReplayArchive<Operation> {
    pub(super) version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) world_mesh: Option<u64>,
    pub(super) targets: Vec<ArchivedTarget<Operation>>,
}
