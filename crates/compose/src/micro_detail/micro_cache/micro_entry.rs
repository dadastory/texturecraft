use std::sync::Arc;

use super::CacheKey;
use crate::cache_budget::{CacheTicket, Ticketed};

/// A built map, the key it was built from and its ledger ticket
pub(super) struct MicroEntry<T> {
    pub(super) key: CacheKey,
    pub(super) built: Arc<T>,
    pub(super) ticket: CacheTicket,
}

impl<T> Ticketed for MicroEntry<T> {
    fn ticket(&self) -> &CacheTicket {
        &self.ticket
    }
}
