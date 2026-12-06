use super::ViewDepth;
use crate::cache_budget::{CacheTicket, Ticketed};

/// A depth view and its ledger ticket
pub(super) struct ProjectorDepthEntry {
    pub(super) view: ViewDepth,
    pub(super) ticket: CacheTicket,
}

impl Ticketed for ProjectorDepthEntry {
    fn ticket(&self) -> &CacheTicket {
        &self.ticket
    }
}
