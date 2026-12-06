//! Settings › Preview options › Local cache budget: the memory TextureCraft's rebuildable caches hold
//!
//! Every rebuildable cache (whole-map fields, curvature sizes, micro details and anchor heights,
//! the layers below an edited one per texture set, projector depth views, painted path tiles and
//! layer thumbnails) counts its entries in one [`CacheLedger`]. The caches have no size of their
//! own: on Auto they keep entries while the system has memory to spare, and when memory gets tight
//! the ledger evicts the least recently used entries across all caches. Memory is tight when the
//! caches hold more than Max RAM for file work's share of the system's memory, or more than the
//! system still has available. A cap set in Local cache budget (in MB) also evicts at the cap.
//! When native memory readings are unavailable, Auto uses the former 256 MiB cache allowance.

use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

mod memory;
pub use memory::Memory;

/// Reads the system's memory when the ledger checks for pressure
pub type MemoryProbe = Box<dyn Fn() -> Memory + Send + Sync>;

/// A cache whose entries the ledger can evict
pub trait Evict: Send + Sync {
    /// Drop the entry holding the ticket numbered `entry`, if it is still there
    fn evict(&self, entry: u64);

    /// Whether eviction only marks the entry and the owner frees it at its next use: nothing
    /// reads such an entry while the ledger evicts it, so it can go even when it is the only one
    fn deferred(&self) -> bool {
        false
    }
}

/// A cache entry that carries its ledger ticket
pub trait Ticketed {
    fn ticket(&self) -> &CacheTicket;
}

/// A cache kept as one list of ticketed entries: eviction drops the entry with the ticket
impl<E: Ticketed + Send> Evict for Mutex<Vec<E>> {
    fn evict(&self, entry: u64) {
        let evicted = {
            let mut entries = self.lock().unwrap_or_else(PoisonError::into_inner);
            entries.iter().position(|cached| cached.ticket().id == entry).map(|index| entries.remove(index))
        };

        // Dropped outside the lock: dropping an entry releases its ticket
        drop(evicted);
    }
}

mod cache_ticket;
pub use cache_ticket::CacheTicket;

mod ledger_slot;

mod ledger_state;

mod cache_ledger;
pub use cache_ledger::CacheLedger;

/// Max RAM for file work's default share, until the settings apply theirs
const DEFAULT_RAM_PERCENT: u8 = 50;

const BYTES_PER_MIB: usize = 1 << 20;

mod ledger_share;

mod evict_flag;
pub use evict_flag::EvictFlag;
pub use ledger_share::LedgerShare;

/// The ledger of the app's caches, reading the system's memory
static LEDGER: LazyLock<Arc<CacheLedger>> = LazyLock::new(|| CacheLedger::new(Box::new(system_memory)));

/// The ledger every cache of the app counts its entries in
pub fn ledger() -> &'static Arc<CacheLedger> {
    &LEDGER
}

/// Apply the settings: Local cache budget (in MB) as a cap (None: Auto) and Max RAM for file work's share
pub fn set_cache_limits(cap_mib: Option<u32>, ram_percent: u8) {
    if LEDGER.set_limits(cap_mib, ram_percent) {
        LEDGER.trim();
    }
}

/// Count a new cache entry of `bytes` held by `owner` in the app's ledger without evicting ([`CacheLedger::register`])
pub fn register(owner: Weak<dyn Evict>, bytes: usize) -> CacheTicket {
    LEDGER.register(owner, bytes)
}

/// Evict the least recently used entries of the app's caches while memory is tight
pub fn trim() {
    LEDGER.trim();
}

/// The bytes the app's caches can still take before memory gets tight
pub fn headroom() -> usize {
    LEDGER.headroom()
}

/// How long a reading of the system's memory stands: caches check it per tile, and a reading
/// costs several file reads
#[cfg(not(target_arch = "wasm32"))]
const MEMORY_READING_LIFETIME: std::time::Duration = std::time::Duration::from_millis(100);

/// The system's memory and what it can still give out, within the process's memory limit
#[cfg(not(target_arch = "wasm32"))]
fn system_memory() -> Memory {
    static READING: Mutex<Option<(std::time::Instant, Memory)>> = Mutex::new(None);
    let mut reading = READING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((taken, memory)) = *reading
        && taken.elapsed() < MEMORY_READING_LIFETIME
    {
        return memory;
    }

    let memory = read_system_memory();
    *reading = Some((std::time::Instant::now(), memory));
    memory
}

#[cfg(not(target_arch = "wasm32"))]
fn read_system_memory() -> Memory {
    let Ok(mut system) = sysinfo::System::new() else { return Memory { total: 0, available: 0 } };
    system.refresh_memory();
    let (mut total, mut available) = (system.total_memory(), system.available_memory());
    if let Some(limits) = system.cgroup_limits() {
        total = total.min(limits.total_memory);
        available = available.min(limits.free_memory);
    }

    Memory { total, available }
}

/// Bytes of one WebAssembly memory page
#[cfg(target_arch = "wasm32")]
const WASM_PAGE_BYTES: u64 = 64 * 1024;

/// A wasm32 module addresses at most 4 GiB; what it has not grown into yet is what it can still take
#[cfg(target_arch = "wasm32")]
fn system_memory() -> Memory {
    let total = 1u64 << 32;
    let grown = core::arch::wasm32::memory_size::<0>() as u64 * WASM_PAGE_BYTES;
    Memory { total, available: total.saturating_sub(grown) }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    const GIB: u64 = 1 << 30;

    mod test_cache_entry;
    use test_cache_entry::TestCacheEntry;

    type Cache = Arc<Mutex<Vec<TestCacheEntry>>>;

    fn add(ledger: &Arc<CacheLedger>, cache: &Cache, bytes: u64) {
        let owner: Weak<dyn Evict> = Arc::downgrade(cache) as Weak<dyn Evict>;
        let ticket = ledger.admit(owner, bytes as usize);
        cache.lock().unwrap().push(TestCacheEntry(ticket));
    }

    /// A ledger whose system reports `total` bytes and the available bytes `available` holds
    fn ledger_with(total: u64, available: &Arc<AtomicU64>) -> Arc<CacheLedger> {
        let available = available.clone();
        CacheLedger::new(Box::new(move || Memory { total, available: available.load(Ordering::Relaxed) }))
    }

    #[test]
    fn a_cache_may_grow_into_the_room_of_entries_used_less_recently_than_it() {
        let available = Arc::new(AtomicU64::new(48 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        ledger.set_cap_bytes(Some(4 * GIB as usize));
        let (cold, hot): (Cache, Cache) = (Arc::default(), Arc::default());
        add(&ledger, &cold, 3 * GIB);
        add(&ledger, &hot, GIB);
        let hot_id = hot.lock().unwrap()[0].0.id;

        assert_eq!(ledger.headroom(), 0, "the cap is full");
        assert_eq!(ledger.headroom_beside(ledger.age(None)) as u64, 4 * GIB, "a new cache counts every entry as room");
        assert_eq!(ledger.headroom_beside(ledger.age(Some(hot_id))) as u64, 3 * GIB, "the hot cache counts the cold entry, not itself");
        let cold_id = cold.lock().unwrap()[0].0.id;

        assert_eq!(ledger.headroom_beside(ledger.age(Some(cold_id))), 0, "the cold cache counts no entry used since");
    }

    #[test]
    fn auto_bounds_cache_growth_when_the_system_cannot_report_memory() {
        let ledger = ledger_with(0, &Arc::new(AtomicU64::new(0)));
        let cache: Cache = Arc::default();
        let room = ledger.headroom();

        assert!(room > 0 && room < usize::MAX);
        let entry_bytes = room as u64 / 2;

        for _ in 0..8 {
            add(&ledger, &cache, entry_bytes);
        }

        assert!(ledger.held_bytes() <= room);
        assert_eq!(ledger.headroom(), room - ledger.held_bytes());
        drop(cache);

        assert_eq!(ledger.headroom(), room);
    }

    #[test]
    fn auto_keeps_every_entry_while_memory_is_free() {
        let available = Arc::new(AtomicU64::new(48 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        let cache: Cache = Arc::default();

        (0..8).for_each(|_| add(&ledger, &cache, 2 * GIB));

        assert_eq!(cache.lock().unwrap().len(), 8, "Auto has no size of its own");
        assert_eq!(ledger.held_bytes() as u64, 16 * GIB);
    }

    #[test]
    fn memory_pressure_evicts_the_least_recently_used_entries_of_every_cache() {
        let available = Arc::new(AtomicU64::new(48 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        let (fields, thumbnails): (Cache, Cache) = (Arc::default(), Arc::default());
        add(&ledger, &fields, GIB);
        add(&ledger, &thumbnails, GIB);
        add(&ledger, &fields, GIB);
        fields.lock().unwrap()[0].0.touch();

        // Other programs leave 1.5 GiB: evicting gives memory back until the caches fit beside it
        available.store(GIB + GIB / 2, Ordering::Relaxed);
        add(&ledger, &fields, GIB);

        assert!(thumbnails.lock().unwrap().is_empty(), "the least recently used entry was another cache's");
        assert_eq!(fields.lock().unwrap().len(), 2, "the touched field and the newest stay");
        assert_eq!(ledger.held_bytes() as u64, 2 * GIB);
    }

    #[test]
    fn more_than_the_ram_share_of_the_system_is_pressure() {
        let available = Arc::new(AtomicU64::new(60 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        ledger.set_limits(None, 25);
        let cache: Cache = Arc::default();

        (0..20).for_each(|_| add(&ledger, &cache, GIB));

        assert_eq!(ledger.held_bytes() as u64, 16 * GIB, "a quarter of 64 GiB");
    }

    #[test]
    fn a_set_cap_evicts_at_the_cap_across_caches() {
        let available = Arc::new(AtomicU64::new(48 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        ledger.set_limits(Some(3 * 1024), 50);
        let (first, second): (Cache, Cache) = (Arc::default(), Arc::default());

        (0..4).for_each(|_| {
            add(&ledger, &first, GIB);
            add(&ledger, &second, GIB);
        });

        assert_eq!(ledger.held_bytes() as u64, 3 * GIB);
        assert_eq!(first.lock().unwrap().len() + second.lock().unwrap().len(), 3);
        let second_bytes = second.lock().unwrap().len() as u64 * GIB;
        drop(first);

        assert_eq!(ledger.held_bytes() as u64, second_bytes, "a dropped cache takes its bytes off");
    }

    #[test]
    fn headroom_leaves_the_system_at_least_as_much_free_as_the_caches_hold() {
        let available = Arc::new(AtomicU64::new(10 * GIB));
        let ledger = ledger_with(64 * GIB, &available);
        let cache: Cache = Arc::default();
        add(&ledger, &cache, 2 * GIB);

        let room = ledger.headroom() as u64;
        available.fetch_sub(room, Ordering::Relaxed);
        add(&ledger, &cache, room);

        assert_eq!(room, 4 * GIB, "(10 GiB free - 2 GiB held) / 2");
        assert_eq!(cache.lock().unwrap().len(), 2, "taking the headroom evicts nothing");
    }

    #[test]
    fn a_lone_cache_its_owner_empties_goes_over_the_cap_and_counts_until_freed() {
        let ledger = CacheLedger::new(Box::new(|| Memory { total: 0, available: 0 }));
        ledger.set_limits(Some(1), 50);
        let list: Cache = Arc::default();
        add(&ledger, &list, 2 << 20);

        assert_eq!(list.lock().unwrap().len(), 1, "a lone list entry stays: the evaluation in progress reads it");
        drop(list);

        let mut share = LedgerShare::in_ledger(ledger.clone());
        share.set_bytes(2 << 20);

        assert!(share.evicted(), "one cache of many tiles over the cap is evicted too");
        assert_eq!((ledger.held_bytes(), ledger.headroom()), (2 << 20, 0), "its bytes count until the owner frees them");
        drop(share);

        assert_eq!(ledger.held_bytes(), 0);
    }
}
