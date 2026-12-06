use serde::{Deserialize, Serialize};

/// Where a list lives among the packed numbers: the byte offset of its first item and how many items there are.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Span {
    pub(crate) at: u64,
    pub(crate) count: u64,
}
