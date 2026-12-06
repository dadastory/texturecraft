use std::collections::{BTreeMap, HashMap};

use super::ledger_slot::LedgerSlot;

#[derive(Default)]
pub(super) struct LedgerState {
    pub(super) held: usize,
    pub(super) next_id: u64,
    pub(super) clock: u64,
    /// Entries by when they were last used, oldest first
    pub(super) by_age: BTreeMap<u64, LedgerSlot>,
    /// When each entry was last used, by ticket
    pub(super) ages: HashMap<u64, u64>,
    /// Evicted entries whose owner has not freed them yet, by ticket: their bytes stay in `held`
    pub(super) pending: HashMap<u64, usize>,
    pub(super) pending_bytes: usize,
    /// Local cache budget (in MB) in bytes; None is Auto
    pub(super) cap: Option<usize>,
    /// Max RAM for file work, percent of the system's memory
    pub(super) ram_percent: u8,
}

impl LedgerState {
    pub(super) fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }
}
