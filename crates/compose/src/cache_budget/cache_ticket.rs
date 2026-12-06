use std::sync::Arc;

use super::CacheLedger;

/// One cache entry counted in a [`CacheLedger`]: using it marks it recently used, dropping it
/// takes its bytes off the count
pub struct CacheTicket {
    pub(super) id: u64,
    pub(super) ledger: Arc<CacheLedger>,
}

impl CacheTicket {
    /// Mark the entry as the most recently used of all caches
    pub fn touch(&self) {
        self.ledger.touch(self.id);
    }
}

impl Drop for CacheTicket {
    fn drop(&mut self) {
        self.ledger.release(self.id);
    }
}

impl std::fmt::Debug for CacheTicket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CacheTicket").field("id", &self.id).finish()
    }
}
