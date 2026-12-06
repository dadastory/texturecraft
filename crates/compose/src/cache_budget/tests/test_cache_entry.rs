use super::{CacheTicket, Ticketed};

/// An entry of a declared size in a cache list
pub(super) struct TestCacheEntry(pub(super) CacheTicket);

impl Ticketed for TestCacheEntry {
    fn ticket(&self) -> &CacheTicket {
        &self.0
    }
}
