use crate::cached_pipelines::CachedPipelines as _;
use crate::gpu_trace::{entry, storage};

pub(super) struct Kernels {
    /// A single row satisfies the island-table binding for passes that never read it
    pub(super) empty_islands: wgpu::Buffer,
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) random_color: wgpu::ComputePipeline,
    pub(super) distance_rows: wgpu::ComputePipeline,
    pub(super) distance_band_minima: wgpu::ComputePipeline,
    pub(super) distance_banded: wgpu::ComputePipeline,
    pub(super) distance_columns: wgpu::ComputePipeline,
    pub(super) border_gradient: wgpu::ComputePipeline,
    pub(super) box_pass: wgpu::ComputePipeline,
    pub(super) keep_covered: wgpu::ComputePipeline,
    pub(super) cover: wgpu::ComputePipeline,
    pub(super) over_cover: wgpu::ComputePipeline,
    pub(super) rust_seed: wgpu::ComputePipeline,
    pub(super) drips: wgpu::ComputePipeline,
    pub(super) checker: wgpu::ComputePipeline,
}

impl Kernels {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        const SHADER_FAMILY: &str = "tc_generator_fields";
        let float = |binding| {
            entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SHADER_FAMILY),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                storage(2, true),
                storage(3, true),
                float(4),
                float(5),
                float(6),
                entry(
                    7,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                float(8),
                storage(9, true),
                storage(10, true),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(SHADER_FAMILY),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let source = [include_str!("../../shaders/noise.wgsl"), include_str!("../../shaders/generator_p3b.wgsl")].join("\n");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(SHADER_FAMILY), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = |name| {
            device.cached_compute_variant(
                wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                },
                SHADER_FAMILY,
            )
        };
        Self {
            empty_islands: crate::gpu_trace::buffer(device, "tc_generator_field_no_islands", &[0; size_of::<[f32; 4]>()]),
            random_color: pipeline("random_color"),
            distance_rows: pipeline("distance_rows"),
            distance_band_minima: pipeline("distance_band_minima"),
            distance_banded: pipeline("distance_banded"),
            distance_columns: pipeline("distance_columns"),
            border_gradient: pipeline("border_gradient"),
            box_pass: pipeline("box_pass"),
            keep_covered: pipeline("keep_covered"),
            cover: pipeline("cover"),
            over_cover: pipeline("over_cover"),
            rust_seed: pipeline("rust_seed"),
            drips: pipeline("drips"),
            checker: pipeline("checker"),
            layout,
        }
    }
}
