use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use super::{CacheLedger, CacheTicket, Evict, EvictFlag, LEDGER};

/// A copy holds no entry: only the original counts its bytes
impl Clone for LedgerShare {
    fn clone(&self) -> Self {
        self.empty()
    }
}

/// A cache counted as one ledger entry whose size changes, for a cache one owner changes through
/// `&mut` (the ledger cannot reach into it): when the ledger evicts the entry, the owner empties
/// the cache at its next use ([`LedgerShare::evicted`]). Its bytes count until the owner drops
/// the share or sets them anew, so an owner that frees the cache elsewhere keeps the share
/// with the freed memory ([`LedgerShare::empty`]).
#[derive(Debug, Default)]
pub struct LedgerShare {
    entry: Option<(CacheTicket, Arc<EvictFlag>)>,
    bytes: usize,
    /// The ledger counting the cache (None: the app's)
    ledger: Option<Arc<CacheLedger>>,
}

impl LedgerShare {
    /// A share counted in `ledger` instead of the app's
    pub fn in_ledger(ledger: Arc<CacheLedger>) -> Self {
        LedgerShare { ledger: Some(ledger), ..LedgerShare::default() }
    }

    /// A share of the same ledger holding nothing
    pub fn empty(&self) -> Self {
        LedgerShare { ledger: self.ledger.clone(), ..LedgerShare::default() }
    }

    /// The ledger counting the cache
    pub fn ledger(&self) -> &Arc<CacheLedger> {
        self.ledger.as_ref().unwrap_or(&LEDGER)
    }

    /// Whether the ledger evicted the cache since its bytes were last set
    pub fn evicted(&self) -> bool {
        self.entry.as_ref().is_some_and(|(_, flag)| flag.0.load(Ordering::Relaxed))
    }

    /// The bytes the cache counts in the ledger (0 once evicted)
    pub fn bytes(&self) -> usize {
        if self.evicted() { 0 } else { self.bytes }
    }

    /// Count the cache's `bytes` as its most recently used entry (0 leaves the ledger)
    pub fn set_bytes(&mut self, bytes: usize) {
        if bytes == self.bytes && !self.evicted() && (bytes == 0) == self.entry.is_none() {
            return;
        }

        self.bytes = bytes;
        if bytes == 0 {
            self.entry = None;
            return;
        }

        match &self.entry {
            Some((ticket, _)) if !self.evicted() => ticket.ledger.resize(ticket.id, bytes),
            _ => {
                let flag = Arc::new(EvictFlag::default());
                let owner: Weak<dyn Evict> = Arc::downgrade(&flag) as Weak<dyn Evict>;
                let ticket = self.ledger().admit(owner, bytes);
                self.entry = Some((ticket, flag));
            }
        }
    }

    /// The cache's entry in the ledger (None while it has none or once evicted)
    pub fn entry(&self) -> Option<u64> {
        self.entry.as_ref().filter(|_| !self.evicted()).map(|(ticket, _)| ticket.id)
    }

    /// Mark the cache as the most recently used
    pub fn touch(&self) {
        if let Some((ticket, _)) = &self.entry {
            ticket.touch();
        }
    }
}
