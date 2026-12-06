use serde::{Deserialize, Serialize};

use super::{per_dab::PerDab, seeds::Seeds};

/// A stroke's flow, hardness, depth and seeds, each kept once when every dab shares it.
#[derive(Serialize, Deserialize)]
pub(crate) struct DabShared {
    pub(crate) flow: PerDab,
    pub(crate) hardness: PerDab,
    pub(crate) depth: PerDab,
    pub(crate) seeds: Seeds,
}
