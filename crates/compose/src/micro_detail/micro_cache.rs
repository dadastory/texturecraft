use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use super::cache_key::CacheKey;
use super::cached_bytes::CachedBytes;
use crate::cache_budget::Evict;

mod micro_entry;

use micro_entry::MicroEntry;

/// Built maps by what they were built from, most recently used last; the cache ledger evicts them
pub(super) struct MicroCache<T> {
    entries: LazyLock<Arc<Mutex<Vec<MicroEntry<T>>>>>,
}

impl<T: CachedBytes + Send + Sync + 'static> MicroCache<T> {
    pub(super) const fn new() -> MicroCache<T> {
        MicroCache { entries: LazyLock::new(Arc::default) }
    }

    /// The map built from `key`, built by `build` when missing (outside the lock: the build runs parallel work)
    pub(super) fn get_or_build(&self, key: CacheKey, build: impl FnOnce() -> T) -> Arc<T> {
        let (found, stale) = {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let stale: Vec<_> = entries.extract_if(.., |entry| entry.key.map.strong_count() == 0).collect();
            let found = entries.iter().find(|entry| entry.key == key).map(|entry| {
                entry.ticket.touch();
                entry.built.clone()
            });
            (found, stale)
        };
        drop(stale);

        if let Some(built) = found {
            return built;
        }

        let built = Arc::new(build());
        let owner: Weak<dyn Evict> = Arc::downgrade(&*self.entries) as Weak<dyn Evict>;
        let replaced = {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let replaced = entries.iter().position(|entry| entry.key == key).map(|index| entries.remove(index));
            entries.push(MicroEntry { key, built: built.clone(), ticket: crate::cache_budget::register(owner, built.bytes()) });
            replaced
        };
        drop(replaced);
        crate::cache_budget::trim();
        built
    }
}
