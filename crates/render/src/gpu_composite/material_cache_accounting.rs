use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::material_cache_submission::MaterialCacheSubmission;
#[cfg(not(target_arch = "wasm32"))]
use super::warm_upload::WarmSlot;

/// Bytes and queue work that can outlive the compositor owning the material pages.
#[derive(Default)]
pub(crate) struct MaterialCacheAccounting {
    pub(crate) bytes: AtomicU64,
    pub(super) pending_submissions: AtomicUsize,
    #[cfg(not(target_arch = "wasm32"))]
    warm_slot: std::sync::Mutex<std::sync::Weak<WarmSlot>>,
}

impl MaterialCacheAccounting {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn observe_warm_slot(&self, device: &wgpu::Device) -> Arc<WarmSlot> {
        let slot = WarmSlot::for_device(device);
        *self.warm_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&slot);
        slot
    }

    /// A failed compositor can leave both page copies and cancelled uploads in flight.
    pub(crate) fn detached_bytes(&self) -> u64 {
        let bytes = self.bytes.load(Ordering::Relaxed);
        #[cfg(not(target_arch = "wasm32"))]
        let bytes = {
            let slot = self.warm_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
            bytes + slot.map_or(0, |slot| slot.bytes())
        };

        bytes
    }

    pub(crate) fn has_pending_submissions(&self) -> bool {
        self.pending_submissions.load(Ordering::Acquire) != 0
    }

    pub(super) fn release_on_completion(self: &Arc<Self>, queue: &wgpu::Queue, charge: impl Send + 'static) {
        let submission = MaterialCacheSubmission::new(self.clone(), charge);
        queue.on_submitted_work_done(move || drop(submission));
    }
}
