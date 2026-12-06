use super::{AA, AlphaSpec, BAND_TEXELS, alpha_levels, dispatch};
use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;

/// The generator's compiled passes, created on first use
pub(crate) struct AlphaGenerator {
    pub(super) generate: wgpu::ComputePipeline,
    pub(super) downsample: wgpu::ComputePipeline,
}

impl AlphaGenerator {
    pub(crate) fn new(device: &wgpu::Device) -> AlphaGenerator {
        let source = [include_str!("../shaders/noise.wgsl"), include_str!("../shaders/alpha_gen.wgsl")].join("\n");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tc_alpha_gen"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = |entry: &str| {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some("tc_alpha_gen"),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        AlphaGenerator { generate: pipeline("generate"), downsample: pipeline("downsample") }
    }

    /// `spec` drawn at `side` texels a side (one sample per texel centre) into a new R32Float
    /// texture with its mip chain (each level the mean of 2×2 texels of the one above)
    pub(crate) fn generate(&self, device: &wgpu::Device, queue: &wgpu::Queue, spec: &AlphaSpec, side: u32) -> wgpu::Texture {
        let levels = alpha_levels(side);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tc_library_alpha"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let level = |mip: u32| texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() });

        let mut words = [0u32; 16];
        words[..4].copy_from_slice(&[spec.kind, side, spec.seed, spec.items.len() as u32]);
        for (word, value) in words[4..12].iter_mut().zip(spec.values) {
            *word = value.to_bits();
        }
        words[12] = AA.to_bits();

        // A storage binding is never empty
        let items: &[[f32; 4]] = if spec.items.is_empty() { &[[0.0; 4]] } else { &spec.items };
        let items = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_library_alpha_items"),
            contents: bytemuck::cast_slice(items),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let top_level = level(0);

        // Separate row-band submissions bound the work in a single dispatch
        let band_rows = ((BAND_TEXELS / side).max(8) & !7).min(side);
        for top in (0..side).step_by(band_rows as usize) {
            words[13] = top;
            let uniform = device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tc_library_alpha_spec"),
                contents: bytemuck::cast_slice(&words),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let entries = [
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: items.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&top_level) },
            ];
            let bind_group =
                device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.generate.get_bind_group_layout(0), entries: &entries });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_library_alpha") });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_library_alpha"), timestamp_writes: None });
            pass.set_pipeline(&self.generate);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(side.div_ceil(8), band_rows.min(side - top).div_ceil(8), 1);
            drop(pass);
            queue.submit([encoder.finish()]);
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_library_alpha") });
        for mip in 1..levels {
            let (above, below) = (level(mip - 1), level(mip));
            let entries = [
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&below) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&above) },
            ];
            let bind_group =
                device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.downsample.get_bind_group_layout(0), entries: &entries });
            dispatch(&mut encoder, &self.downsample, &bind_group, side >> mip);
        }
        queue.submit([encoder.finish()]);
        texture
    }
}
