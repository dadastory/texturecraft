use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};

use super::ledger_slot::LedgerSlot;
use super::ledger_state::LedgerState;
use super::{BYTES_PER_MIB, CacheTicket, DEFAULT_RAM_PERCENT, Evict, MemoryProbe};

/// The bytes all rebuildable caches hold, and their entries from least to most recently used
pub struct CacheLedger {
    state: Mutex<LedgerState>,
    memory: MemoryProbe,
}

impl std::fmt::Debug for CacheLedger {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("CacheLedger").field("held", &self.held_bytes()).finish()
    }
}

impl CacheLedger {
    /// A ledger on Auto reading the system's memory through `memory`, with Max RAM for file work's default share
    pub fn new(memory: MemoryProbe) -> Arc<CacheLedger> {
        let state = LedgerState { ram_percent: DEFAULT_RAM_PERCENT, ..LedgerState::default() };
        Arc::new(CacheLedger { state: Mutex::new(state), memory })
    }

    /// Evict at `cap_mib` MiB as well as under memory pressure (None: Auto), and
    /// count more than `ram_percent` percent of the system's memory as pressure; 0 MiB is Auto too.
    /// Returns whether they changed.
    pub fn set_limits(&self, cap_mib: Option<u32>, ram_percent: u8) -> bool {
        let mut state = self.lock();
        let cap = cap_mib.filter(|&mib| mib > 0).map(|mib| (mib as usize).saturating_mul(BYTES_PER_MIB));
        let ram_percent = ram_percent.clamp(1, 100);
        let changed = (cap, ram_percent) != (state.cap, state.ram_percent);
        state.cap = cap;
        state.ram_percent = ram_percent;
        changed
    }

    /// Evict at `cap` bytes as well as under memory pressure (None: Auto)
    #[cfg(test)]
    pub(crate) fn set_cap_bytes(&self, cap: Option<usize>) {
        self.lock().cap = cap;
    }

    /// The bytes the caches hold together
    pub fn held_bytes(&self) -> usize {
        self.lock().held
    }

    /// Read held bytes and the configured cap (None for Auto).
    /// Returns no snapshot while the ledger is busy.
    pub fn try_held_and_cap_bytes(&self) -> Option<(usize, Option<usize>)> {
        let state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(state)) => state.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };

        Some((state.held, state.cap))
    }

    /// Count a new entry of `bytes` held by `owner` as the most recently used, then evict the
    /// least recently used entries of every cache while memory is tight. Call it with the
    /// owner's lock released: eviction locks the caches it evicts from.
    pub fn admit(self: &Arc<Self>, owner: Weak<dyn Evict>, bytes: usize) -> CacheTicket {
        let ticket = self.register(owner, bytes);
        self.trim();

        ticket
    }

    /// Count a new entry of `bytes` held by `owner` as the most recently used without evicting:
    /// call it while holding the owner's lock and push the entry before the lock goes, then
    /// [`CacheLedger::trim`] with the lock released, so no eviction can miss the entry
    pub fn register(self: &Arc<Self>, owner: Weak<dyn Evict>, bytes: usize) -> CacheTicket {
        let deferred = owner.upgrade().is_some_and(|owner| owner.deferred());
        let id = {
            let mut state = self.lock();
            let id = state.next_id;
            state.next_id += 1;
            let age = state.tick();
            state.by_age.insert(age, LedgerSlot { id, bytes, owner, deferred });
            state.ages.insert(id, age);
            state.held = state.held.saturating_add(bytes);
            id
        };

        CacheTicket { id, ledger: self.clone() }
    }

    /// Evict least recently used entries across all caches while the caches hold more than the
    /// cap or memory is tight. The most recently used entry stays unless its owner frees it at
    /// its next use ([`Evict::deferred`]): otherwise the evaluation in progress reads it.
    /// Evicted bytes count until their entry is freed, so no cache is offered them meanwhile.
    pub fn trim(&self) {
        let victims = {
            let mut state = self.lock();
            if state.by_age.first_key_value().is_none_or(|(_, slot)| state.by_age.len() == 1 && !slot.deferred) {
                return;
            }

            let memory = (self.memory)();
            let share = usize::try_from(memory.total.saturating_mul(u64::from(state.ram_percent)) / 100).unwrap_or(usize::MAX);
            let available = usize::try_from(memory.available).unwrap_or(usize::MAX);
            let cap = memory.cache_cap(state.cap);
            let mut victims = Vec::new();

            loop {
                // Bytes on their way out go back to what the system has available
                let live = state.held.saturating_sub(state.pending_bytes);
                let over_cap = cap.is_some_and(|cap| live > cap);
                let over_share = memory.total != 0 && live > share;
                let over_available = memory.total != 0 && live > available.saturating_add(state.pending_bytes);
                if !(over_cap || over_share || over_available) {
                    break;
                }

                let lone = state.by_age.len() == 1;
                let Some(entry) = state.by_age.first_entry() else { break };
                if lone && !entry.get().deferred {
                    break;
                }

                let slot = entry.remove();
                state.ages.remove(&slot.id);
                state.pending.insert(slot.id, slot.bytes);
                state.pending_bytes = state.pending_bytes.saturating_add(slot.bytes);
                victims.push(slot);
            }
            victims
        };

        // Evict with the ledger unlocked: dropping an entry releases its ticket
        for slot in victims {
            if let Some(owner) = slot.owner.upgrade() {
                owner.evict(slot.id);
            }
        }
    }

    /// The bytes the caches can still take before memory gets tight (`usize::MAX` when nothing says)
    pub fn headroom(&self) -> usize {
        let (held, pending, cap, ram_percent) = {
            let state = self.lock();
            (state.held, state.pending_bytes, state.cap, state.ram_percent)
        };
        self.room(held, pending, 0, cap, ram_percent)
    }

    /// When `entry` was last used (None, or an entry the ledger no longer has: now), for
    /// [`Self::headroom_beside`]
    pub fn age(&self, entry: Option<u64>) -> u64 {
        let state = self.lock();
        entry.and_then(|id| state.ages.get(&id).copied()).unwrap_or(state.clock.saturating_add(1))
    }

    /// [`Self::headroom`] for a cache last used at `age` ([`Self::age`]), counting the entries
    /// used less recently than that as room too: its growth evicts them first, so a cache in use
    /// is not kept small by caches nothing has read since, while caches read since keep theirs
    pub fn headroom_beside(&self, age: u64) -> usize {
        let (held, pending, reclaimable, cap, ram_percent) = {
            let state = self.lock();
            let reclaimable = state.by_age.range(..age).fold(0usize, |sum, (_, slot)| sum.saturating_add(slot.bytes));
            (state.held, state.pending_bytes, reclaimable, state.cap, state.ram_percent)
        };
        self.room(held, pending, reclaimable, cap, ram_percent)
    }

    /// The room left with `held` bytes counted, `pending` of them evicted but not yet freed and
    /// `reclaimable` more of them evictable
    fn room(&self, held: usize, pending: usize, reclaimable: usize, cap: Option<usize>, ram_percent: u8) -> usize {
        let kept = held.saturating_sub(reclaimable);
        let memory = (self.memory)();
        let mut room = memory.cache_cap(cap).map_or(usize::MAX, |cap| cap.saturating_sub(kept));
        if memory.total != 0 {
            let share = usize::try_from(memory.total.saturating_mul(u64::from(ram_percent)) / 100).unwrap_or(usize::MAX);
            let available = usize::try_from(memory.available).unwrap_or(usize::MAX);

            // Pending and reclaimable entries return their bytes when freed
            let free = available.saturating_add(pending).saturating_add(reclaimable);

            // Growth consumes available memory as well as cache headroom
            room = room.min(share.saturating_sub(kept)).min(free.saturating_sub(kept) / 2);
        }

        room
    }

    /// Change the bytes of entry `id` and mark it the most recently used, then evict while memory is tight
    pub(super) fn resize(&self, id: u64, bytes: usize) {
        {
            let mut state = self.lock();
            let Some(age) = state.ages.get(&id).copied() else { return };
            let Some(mut slot) = state.by_age.remove(&age) else { return };
            state.held = state.held.saturating_sub(slot.bytes).saturating_add(bytes);
            slot.bytes = bytes;
            let newest = state.tick();
            state.by_age.insert(newest, slot);
            state.ages.insert(id, newest);
        }
        self.trim();
    }

    pub(super) fn touch(&self, id: u64) {
        let mut state = self.lock();
        let Some(age) = state.ages.get(&id).copied() else { return };
        let Some(slot) = state.by_age.remove(&age) else { return };
        let newest = state.tick();
        state.by_age.insert(newest, slot);
        state.ages.insert(id, newest);
    }

    pub(super) fn release(&self, id: u64) {
        let mut state = self.lock();
        if let Some(age) = state.ages.remove(&id) {
            if let Some(slot) = state.by_age.remove(&age) {
                state.held = state.held.saturating_sub(slot.bytes);
            }
        } else if let Some(bytes) = state.pending.remove(&id) {
            state.held = state.held.saturating_sub(bytes);
            state.pending_bytes = state.pending_bytes.saturating_sub(bytes);
        }
    }

    fn lock(&self) -> MutexGuard<'_, LedgerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
