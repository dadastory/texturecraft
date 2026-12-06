use super::{Arc, WarmSelection, Weak};

pub(super) struct WarmScope {
    pub(super) identity: Weak<()>,
    pub(super) ts: usize,
    pub(super) shift: u32,
}

impl WarmScope {
    pub(super) fn of(selection: WarmSelection<'_>) -> Self {
        Self { identity: Arc::downgrade(selection.identity), ts: selection.ts, shift: selection.shift }
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        self.ts == other.ts && self.shift == other.shift && self.identity.ptr_eq(&other.identity)
    }
}
