use crate::PipelineCompiles;
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// Progress rounds that requested one shared pipeline before its compile finished.
pub(super) struct CompileObservers(Mutex<Option<Vec<Weak<PipelineCompiles>>>>);

impl CompileObservers {
    pub(super) fn new(owner: &Arc<PipelineCompiles>) -> Self {
        owner.start();
        Self(Mutex::new(Some(vec![Arc::downgrade(owner)])))
    }

    pub(super) fn observe(&self, owner: &Arc<PipelineCompiles>) {
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(rounds) = active.as_mut() else { return };
        let observer = Arc::downgrade(owner);
        if !rounds.iter().any(|round| round.ptr_eq(&observer)) {
            owner.start();
            rounds.push(observer);
        }
    }

    pub(super) fn finish(&self) {
        let rounds = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        for owner in rounds.into_iter().flatten().filter_map(|round| round.upgrade()) {
            owner.finish();
        }
    }
}
