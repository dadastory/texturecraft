use super::{pipeline_features::PipelineFeatures, pipeline_variants::PipelineVariants};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

#[derive(Default)]
pub(crate) struct DeviceVariants(Mutex<BTreeMap<PipelineFeatures, Arc<Mutex<PipelineVariants>>>>);

impl DeviceVariants {
    pub(super) fn entry(&self, features: PipelineFeatures) -> Arc<Mutex<PipelineVariants>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).entry(features).or_default().clone()
    }

    pub(super) fn find(&self, features: PipelineFeatures) -> Option<Arc<Mutex<PipelineVariants>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&features).cloned()
    }
}

/// Viewport requests poll only their own feature set while immediate operations can wait.
pub(super) fn lock_variant(variant: &Mutex<PipelineVariants>, wait: bool) -> Option<MutexGuard<'_, PipelineVariants>> {
    if wait {
        return Some(variant.lock().unwrap_or_else(PoisonError::into_inner));
    }

    match variant.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}
