use super::{BTreeMap, QuickMaskAlpha, QuickMaskOverlay, TileImage, coverage_texture, upload_coverage};
use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;

pub(crate) struct QuickMaskGpu {
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(super) empty: wgpu::TextureView,
    pub(super) coverage: BTreeMap<usize, (TileImage, wgpu::TextureView)>,
}

impl QuickMaskGpu {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let texture_entry = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tc_quick_mask"),
            entries: &[
                texture_entry(0, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(1, wgpu::TextureSampleType::Uint),
                texture_entry(2, wgpu::TextureSampleType::Uint),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tc_quick_mask"),
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_quick_mask"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/quick_mask.wgsl").into()),
        });
        let pipeline = device.cached_render_pipeline(wgpu::RenderPipelineDescriptor {
            label: Some("tc_quick_mask"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, empty: coverage_texture(device, (1, 1)).create_view(&Default::default()), coverage: BTreeMap::new() }
    }

    pub(crate) fn clear_coverage(&mut self) {
        self.coverage.clear();
    }

    pub(crate) fn retain_texture_sets(&mut self, count: usize) {
        self.coverage.retain(|&ts, _| ts < count);
    }

    pub(crate) fn bindings(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        ts: usize,
        extent: (u32, u32),
        base: &wgpu::TextureView,
        overlay: &QuickMaskOverlay,
    ) -> wgpu::BindGroup {
        let mask = &overlay.mask;
        let committed = if mask.allocated_count() == 0 {
            self.coverage.remove(&ts);
            self.empty.clone()
        } else {
            // The coverage extent follows the display shift: a new extent uploads again
            let stale =
                |(previous, view): &(TileImage, wgpu::TextureView)| !previous.same_tiles(mask) || (view.texture().width(), view.texture().height()) != extent;
            if self.coverage.get(&ts).is_none_or(stale) {
                self.coverage.remove(&ts);
                self.coverage.insert(ts, (mask.clone(), upload_coverage(device, queue, extent, mask)));
            }
            self.coverage.get(&ts).map_or_else(|| self.empty.clone(), |(_, view)| view.clone())
        };
        let (stroke, opacity, erase) = match &overlay.stroke {
            Some((QuickMaskAlpha::Gpu(view), opacity, erase)) => (view.clone(), *opacity, *erase),
            Some((QuickMaskAlpha::Cpu(mask), opacity, erase)) => (upload_coverage(device, queue, extent, mask), *opacity, *erase),
            None => (self.empty.clone(), 0.0, false),
        };
        let params = [extent.0, extent.1, u32::from(overlay.inverted), u32::from(erase), opacity.to_bits(), 0, 0, 0];
        let uniforms = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_quick_mask_params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_quick_mask"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(base) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&committed) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&stroke) },
                wgpu::BindGroupEntry { binding: 3, resource: uniforms.as_entire_binding() },
            ],
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::headless::Headless;

    /// After a display shift change the committed mask uploads again at the new extent instead of
    /// stretching the old upload
    #[test]
    fn a_shift_change_uploads_the_mask_coverage_at_the_new_extent() {
        let Some(gpu) = Headless::for_required_tests() else { return };
        let mut quick_mask = QuickMaskGpu::new(&gpu.device);
        let base = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("tc_test_base"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let mut mask = TileImage::new(64, 64, 1);
        mask.set(0, 0, &[u16::MAX]);
        let overlay = QuickMaskOverlay { mask, inverted: false, stroke: None };
        for extent in [(64, 64), (32, 32)] {
            quick_mask.bindings((&gpu.device, &gpu.queue), 0, extent, &base, &overlay);
            let texture = quick_mask.coverage.get(&0).map(|(_, view)| view.texture().size());
            assert_eq!(texture.map(|size| (size.width, size.height)), Some(extent), "coverage at the overlay's extent");
        }
    }
}
