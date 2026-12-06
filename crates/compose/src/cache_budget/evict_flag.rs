use std::sync::atomic::{AtomicBool, Ordering};

use super::Evict;

/// Sets itself when the ledger evicts the cache that owns it
#[derive(Debug, Default)]
pub struct EvictFlag(pub(super) AtomicBool);

impl Evict for EvictFlag {
    fn evict(&self, _entry: u64) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn deferred(&self) -> bool {
        true
    }
}
