//! Every TextureCraft compute and render pass uses the cache registered for its actual device.
use std::hash::Hash;
#[cfg(not(target_arch = "wasm32"))]
use std::hash::{DefaultHasher, Hasher};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex, PoisonError, Weak};

#[cfg(not(target_arch = "wasm32"))]
use crate::pipeline_compiles::DevicePipelines;

#[cfg(not(target_arch = "wasm32"))]
static DEVICES: Mutex<Vec<Weak<DevicePipelines>>> = Mutex::new(Vec::new());

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn register(owner: &Arc<DevicePipelines>, disk: crate::pipeline_cache::DiskPipelineCache) -> bool {
    let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
    devices.retain(|entry| entry.strong_count() > 0);
    if devices.iter().filter_map(Weak::upgrade).any(|entry| entry.owner.get() == owner.owner.get()) || owner.disk.set(disk).is_err() {
        return false;
    }

    devices.push(Arc::downgrade(owner));
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn registered(device: &wgpu::Device) -> Option<Arc<DevicePipelines>> {
    // An isolated GL instance can assign the same device ID as a Vulkan cache owner
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return None;
    }

    DEVICES.lock().unwrap_or_else(PoisonError::into_inner).iter().filter_map(Weak::upgrade).find(|entry| entry.owner.get() == Some(device))
}

pub(crate) trait CachedPipelines {
    fn cached_compute_pipeline(&self, desc: wgpu::ComputePipelineDescriptor<'_>) -> wgpu::ComputePipeline {
        self.cached_compute_variant(desc, ())
    }

    /// Include the inputs that generated this shader when its WGSL varies under one label
    fn cached_compute_variant(&self, desc: wgpu::ComputePipelineDescriptor<'_>, source_variant: impl Hash) -> wgpu::ComputePipeline;
    fn cached_render_pipeline(&self, desc: wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline;
}

#[cfg(not(target_arch = "wasm32"))]
fn hash_options(options: &wgpu::PipelineCompilationOptions<'_>, key: &mut DefaultHasher) {
    options.zero_initialize_workgroup_memory.hash(key);
    for (name, value) in options.constants {
        (name, value.to_bits()).hash(key);
    }
}

impl CachedPipelines for wgpu::Device {
    fn cached_compute_variant(&self, desc: wgpu::ComputePipelineDescriptor<'_>, source_variant: impl Hash) -> wgpu::ComputePipeline {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(owner) = registered(self)
            && let Some(disk) = owner.disk.get()
            && desc.cache.is_none_or(|explicit| explicit == &disk.cache)
        {
            let mut key = DefaultHasher::new();
            ("compute", desc.label, desc.entry_point, source_variant).hash(&mut key);
            hash_options(&desc.compilation_options, &mut key);
            let key = key.finish();
            let pipeline = disk.build(
                self,
                key,
                || crate::pipeline_cache::PipelineBuildScope::record(self, &owner, key),
                |cache| self.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { cache: Some(cache), ..desc }),
            );
            owner.schedule_save();
            return pipeline;
        }

        #[cfg(target_arch = "wasm32")]
        let _ = source_variant;
        self.create_compute_pipeline(&desc)
    }

    fn cached_render_pipeline(&self, desc: wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(owner) = registered(self)
            && let Some(disk) = owner.disk.get()
            && desc.cache.is_none_or(|explicit| explicit == &disk.cache)
        {
            let mut key = DefaultHasher::new();
            ("render", desc.label, desc.vertex.entry_point, desc.vertex.buffers).hash(&mut key);
            (&desc.primitive, &desc.depth_stencil, &desc.multisample, desc.multiview_mask).hash(&mut key);
            hash_options(&desc.vertex.compilation_options, &mut key);
            desc.fragment.is_some().hash(&mut key);
            if let Some(fragment) = &desc.fragment {
                (fragment.entry_point, fragment.targets).hash(&mut key);
                hash_options(&fragment.compilation_options, &mut key);
            }

            let key = key.finish();
            let pipeline = disk.build(
                self,
                key,
                || crate::pipeline_cache::PipelineBuildScope::record(self, &owner, key),
                |cache| self.create_render_pipeline(&wgpu::RenderPipelineDescriptor { cache: Some(cache), ..desc }),
            );
            owner.schedule_save();
            return pipeline;
        }
        self.create_render_pipeline(&desc)
    }
}
