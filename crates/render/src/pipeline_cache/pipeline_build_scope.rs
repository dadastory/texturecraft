use crate::pipeline_compiles::DevicePipelines;
use std::cell::RefCell;
use std::sync::Arc;

type Builds = (wgpu::Device, Vec<(Arc<DevicePipelines>, u64)>);

thread_local! {
    static ACTIVE: RefCell<Option<Builds>> = const { RefCell::new(None) };
}

/// Keys created within the current thread's native wgpu error scopes.
pub(crate) struct PipelineBuildScope {
    parent: Option<Builds>,
}

impl PipelineBuildScope {
    pub(crate) fn enter(device: &wgpu::Device) -> Self {
        Self { parent: ACTIVE.replace(Some((device.clone(), Vec::new()))) }
    }

    pub(crate) fn record(device: &wgpu::Device, owner: &Arc<DevicePipelines>, key: u64) {
        let recorded = ACTIVE.with_borrow_mut(|active| {
            let Some((scoped_device, builds)) = active else { return false };
            if scoped_device != device {
                return false;
            }

            builds.push((owner.clone(), key));
            true
        });

        // Outside a checked build the driver data can be saved without advertising a key
        if !recorded && let Some(disk) = owner.disk.get() {
            disk.mark_changed();
        }
    }

    pub(crate) fn commit(self) {
        if let Some((_, builds)) = ACTIVE.take() {
            for (owner, key) in builds {
                if let Some(disk) = owner.disk.get() {
                    disk.record_key(key);
                    owner.schedule_save();
                }
            }
        }
    }
}

impl Drop for PipelineBuildScope {
    fn drop(&mut self) {
        ACTIVE.set(self.parent.take());
    }
}
