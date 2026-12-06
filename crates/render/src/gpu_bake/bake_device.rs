use super::{Params, bake_adapter};
use crate::cached_pipelines::CachedPipelines as _;
use crate::gpu_trace::{entry, scoped, storage};
use std::sync::Arc;

pub(super) struct BakeDevice {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) name: String,
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) transfer: wgpu::ComputePipeline,
    pub(super) hemisphere: wgpu::ComputePipeline,
    /// Bytes between the per-dispatch parameter blocks (the dynamic uniform offset alignment).
    pub(super) stride: usize,
}

impl BakeDevice {
    pub(super) fn new() -> Result<BakeDevice, String> {
        let (adapter, name, limits) = bake_adapter()?;
        let required_features = adapter.features() & wgpu::Features::PIPELINE_CACHE;
        let mut desc = wgpu::DeviceDescriptor { label: Some("tc_bake"), required_limits: limits, required_features, ..Default::default() };
        crate::gpu_memory::configure_device_memory(&adapter, &mut desc);
        let (device, queue) = pollster::block_on(adapter.request_device(&desc)).map_err(|e| format!("no GPU device: {e}"))?;

        // Each GPU call has an error scope so the default handler should leave failures to those scopes
        device.on_uncaptured_error(Arc::new(|_| {}));
        Self::from_device(device, queue, name)
    }

    pub(super) fn from_device(device: wgpu::Device, queue: wgpu::Queue, name: String) -> Result<BakeDevice, String> {
        let cache = crate::pipeline_cache::for_device(&device, "bake");
        let (layout, transfer, hemisphere) = scoped(&device, "GPU baking: pipelines", || {
            let params = wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(size_of::<Params>() as u64),
            };
            let entries = [entry(0, params), storage(1, true), storage(2, true), storage(3, true), storage(4, false)];
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("tc_bake"), entries: &entries });
            let source = concat!(include_str!("../shaders/rays.wgsl"), include_str!("../shaders/bake.wgsl"));
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tc_bake"), source: wgpu::ShaderSource::Wgsl(source.into()) });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("tc_bake"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipe = |entry_point: &str| {
                device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                    label: Some(entry_point),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            (layout, pipe("transfer_main"), pipe("hemisphere_main"))
        })?;
        let stride = size_of::<Params>().next_multiple_of(device.limits().min_uniform_buffer_offset_alignment.max(1) as usize);
        cache.save();
        Ok(BakeDevice { device, queue, name, layout, transfer, hemisphere, stride })
    }

    /// The largest storage buffer this device binds.
    pub(super) fn max_buffer(&self) -> u64 {
        let l = self.device.limits();
        l.max_storage_buffer_binding_size.min(l.max_buffer_size)
    }
}
