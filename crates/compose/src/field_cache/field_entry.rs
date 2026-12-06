use std::sync::Arc;

use crate::cache_budget::{CacheTicket, Ticketed};
use crate::field_cache_key::FieldCacheKey;

/// A built field, the key it was built from and its ledger ticket
pub(super) struct FieldEntry {
    pub(super) key: FieldCacheKey,
    pub(super) field: Arc<Vec<f32>>,
    pub(super) ticket: CacheTicket,
}

impl Ticketed for FieldEntry {
    fn ticket(&self) -> &CacheTicket {
        &self.ticket
    }
}
