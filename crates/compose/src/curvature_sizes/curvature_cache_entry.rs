use std::sync::{Arc, Weak};

use texturecraft_core::BlockScales;

use super::{CacheKey, CurvatureSizes};
use crate::cache_budget::{CacheTicket, Ticketed};

/// Built sizes by the curvature data they come from, their layout and the tiles' scales, with their ledger ticket.
pub(super) struct CurvatureCacheEntry {
    pub(super) source: Weak<Vec<f32>>,
    pub(super) key: CacheKey,
    pub(super) scales: BlockScales,
    pub(super) sizes: Arc<CurvatureSizes>,
    pub(super) ticket: CacheTicket,
}

impl Ticketed for CurvatureCacheEntry {
    fn ticket(&self) -> &CacheTicket {
        &self.ticket
    }
}
