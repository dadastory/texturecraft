#[cfg(not(target_arch = "wasm32"))]
use crate::pipeline_cache::DiskPipelineCache;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicBool;

/// Compiled handles and driver data belong to a device. Each renderer keeps its own progress and inputs.
#[derive(Default)]
pub(crate) struct DevicePipelines {
    pub(crate) owner: std::sync::OnceLock<wgpu::Device>,
    pub(crate) variants: Arc<crate::gpu_composite::DeviceVariants>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) queue: Arc<crate::compile_queue::CompileQueue>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) filters: crate::gpu_neighbourhood::FilterPipelines,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) disk: OnceLock<DiskPipelineCache>,
    /// Wakes the viewport after a background cache size change
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) cache_size_changed: OnceLock<Arc<super::CacheSizeChanged>>,
    /// A background save of the disk cache is queued
    #[cfg(not(target_arch = "wasm32"))]
    save_queued: Arc<AtomicBool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DevicePipelines {
    /// Write newly compiled driver data soon, so a process that ends without closing (headless
    /// rendering, automation) keeps it. One background save waits at a time, until no compile is
    /// queued, and writes everything compiled until it runs.
    pub(crate) fn schedule_save(self: &Arc<Self>) {
        if !self.disk.get().is_some_and(DiskPipelineCache::unsaved) {
            return;
        }

        // A waiting save does not keep the pipelines alive, so closing still saves them in Drop
        // A save that cannot be queued is retried by the next compile and made at exit
        let owner = Arc::downgrade(self);
        let _ = self.queue.submit_when_idle(&self.save_queued, move || {
            if let Some(owner) = owner.upgrade() {
                owner.save_disk();
            }
        });
    }

    /// Write the disk cache now. A failed write is logged: the next start compiles as without it.
    /// The size wakeup runs when the file's size changed.
    pub(crate) fn save_disk(&self) {
        let Some(cache) = self.disk.get() else { return };

        match cache.save() {
            Ok(true) => {
                if let Some(notify) = self.cache_size_changed.get() {
                    notify();
                }
            }
            Ok(false) => {}
            Err(error) => log::warn!("the GPU pipeline cache could not be saved: {error}"),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for DevicePipelines {
    fn drop(&mut self) {
        if let Some(cache) = self.disk.get()
            && let Err(error) = cache.save()
        {
            log::warn!("the GPU pipeline cache could not be saved: {error}");
        }
    }
}
