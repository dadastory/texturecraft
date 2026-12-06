use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;
use std::sync::Arc;

use wgpu::util::DeviceExt;

use super::AuxSource;
use super::source_owner::SourceOwner;

/// The aux view pipeline and the source texels it uploaded, kept while their owners live
pub(crate) struct AuxViewGpu {
    pub(crate) pipeline: wgpu::RenderPipeline,
    sources: Vec<(SourceOwner, wgpu::Texture)>,
}

/// Mode words of `aux_view.wgsl`
const MESH_MAP: u32 = 0;
const IMAGE: u32 = 1;
const ID_MASK: u32 = 2;

impl AuxViewGpu {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let texture_entry = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension, multisampled: false },
            count: None,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tc_aux_view"),
            entries: &[
                texture_entry(0, wgpu::TextureViewDimension::D2Array),
                texture_entry(1, wgpu::TextureViewDimension::D2),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tc_aux_view"),
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_aux_view"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/aux_view.wgsl").into()),
        });
        let pipeline = device.cached_render_pipeline(wgpu::RenderPipelineDescriptor {
            label: Some("tc_aux_view"),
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
        Self { pipeline, sources: Vec::new() }
    }

    /// Drop every uploaded source (the aux view changed, or memory ran out).
    pub(crate) fn release_sources(&mut self) {
        self.sources.clear();
    }

    /// The bind group drawing `source` into an aux texture of `extent` on a texture set of
    /// `working` texels; None for a flat fill (a clear draws it).
    pub(crate) fn bindings(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        source: &AuxSource,
        extent: (u32, u32),
        working: (u32, u32),
    ) -> Option<wgpu::BindGroup> {
        self.sources.retain(|(owner, _)| owner.alive());
        let (mode, components, size, values) = match source {
            AuxSource::Fill(_) => return None,
            AuxSource::MeshMap { data, components, width, .. } => {
                let height = (data.len() / (*width as usize * components).max(1)) as u32;
                let values = self.values(device, queue, SourceOwner::Map(Arc::downgrade(data)), &data[..(*width as usize) * (height as usize) * components]);
                (MESH_MAP, *components as u32, (*width, height), values)
            }
            AuxSource::Image(image) | AuxSource::IdMask(image) => {
                let mode = if matches!(source, AuxSource::Image(_)) { IMAGE } else { ID_MASK };
                let texels = &image.rgba[..(image.width as usize * image.height as usize).min(image.rgba.len())];
                let values = self.values(device, queue, SourceOwner::Image(Arc::downgrade(image)), bytemuck::cast_slice(texels));
                (mode, 4, (image.width, image.height), values)
            }
        };

        let (block, columns, scales) = match source {
            AuxSource::MeshMap { block_scales, .. } => block_scales.layout(),
            _ => (0, 0, &[][..]),
        };
        let (block, scales) = if scales.is_empty() { (0, &[1.0][..]) } else { (block.max(1), scales) };
        let scale_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("tc_aux_view_scales"),
                size: wgpu::Extent3d { width: scales.len() as u32, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(scales),
        );
        let params = [mode, components, block, columns, extent.0, extent.1, working.0, working.1, size.0, size.1, scales.len() as u32, 0];
        let uniforms = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_aux_view_params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let values = values.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let scales = scale_texture.create_view(&Default::default());
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_aux_view"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&values) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&scales) },
                wgpu::BindGroupEntry { binding: 2, resource: uniforms.as_entire_binding() },
            ],
        }))
    }

    /// The texture holding `values` for `owner`, uploaded on first use: one float per texel,
    /// wrapped across the rows of the device's widest texture and, past its tallest, its layers.
    fn values(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, owner: SourceOwner, values: &[f32]) -> wgpu::Texture {
        if let Some((_, texture)) = self.sources.iter().find(|(entry, _)| entry.same(&owner)) {
            return texture.clone();
        }

        let side = device.limits().max_texture_dimension_2d.max(1) as usize;
        let count = values.len().max(1);
        let width = count.min(side);
        let rows = count.div_ceil(width);
        let height = rows.min(side);
        // GL picks a texture's target from its layers: at least two keep it an array (six of a square, a cube)
        let layers = match rows.div_ceil(height).max(2) {
            6 if width == height => 7,
            layers => layers,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tc_aux_view_values"),
            size: wgpu::Extent3d { width: width as u32, height: height as u32, depth_or_array_layers: layers as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        // Whole rows of each layer, then the last row's start
        let write = |first: usize, texels: &[f32]| {
            let (layer, row) = (first / width / height, first / width % height);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: row as u32, z: layer as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(texels),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width as u32 * 4), rows_per_image: None },
                wgpu::Extent3d { width: texels.len().min(width) as u32, height: texels.len().div_ceil(width) as u32, depth_or_array_layers: 1 },
            );
        };
        for (index, layer) in values.chunks(width * height).enumerate() {
            let whole = layer.len() / width * width;
            if whole > 0 {
                write(index * width * height, &layer[..whole]);
            }
            if layer.len() > whole {
                write(index * width * height + whole, &layer[whole..]);
            }
        }
        self.sources.push((owner, texture.clone()));
        texture
    }
}
