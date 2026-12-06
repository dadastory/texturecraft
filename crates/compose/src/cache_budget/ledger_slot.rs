use std::sync::Weak;

use super::Evict;

/// An entry the ledger counts: its bytes and the cache holding it
pub(super) struct LedgerSlot {
    pub(super) id: u64,
    pub(super) bytes: usize,
    pub(super) owner: Weak<dyn Evict>,
    pub(super) deferred: bool,
}
