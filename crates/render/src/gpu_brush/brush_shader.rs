use std::sync::{Mutex, PoisonError};

use super::brush_compile::compile_brush_pipeline;
use super::smudge::SmudgePipelines;
use crate::cached_pipelines::CachedPipelines as _;
use crate::gpu_trace::{entry, storage};

#[derive(Clone)]
pub(super) struct BrushShader {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    inputs: wgpu::BindGroupLayout,
}

impl BrushShader {
    pub(super) fn get(shared: &Mutex<Option<Self>>, device: &wgpu::Device) -> Result<Self, String> {
        let mut shader = shared.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shader) = shader.as_ref() {
            return Ok(shader.clone());
        }

        let ready = compile_brush_pipeline(device, "GPU brush shader", || Self::new(device))?;
        *shader = Some(ready.clone());
        Ok(ready)
    }

    fn new(device: &wgpu::Device) -> Self {
        let texture_entry = |binding, sample_type| {
            entry(binding, wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false })
        };
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tc_brush_inputs"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                storage(1, true),
                storage(2, true),
                texture_entry(3, wgpu::TextureSampleType::Uint),
                storage(4, true),
                texture_entry(5, wgpu::TextureSampleType::Uint),
                texture_entry(6, wgpu::TextureSampleType::Float { filterable: false }),
                storage(7, true),
                storage(8, true),
                storage(9, false),
                texture_entry(10, wgpu::TextureSampleType::Float { filterable: false }),
                texture_entry(11, wgpu::TextureSampleType::Uint),
                storage(12, true),
            ],
        });
        let layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("tc_brush"), bind_group_layouts: &[Some(&inputs)], immediate_size: 0 });
        let source = concat!(
            include_str!("../shaders/rays.wgsl"),
            "\n",
            include_str!("../shaders/noise.wgsl"),
            "\n",
            include_str!("../shaders/brush.wgsl"),
            "\n",
            include_str!("../shaders/smudge.wgsl")
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("tc_brush"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        Self { shader, layout, inputs }
    }

    pub(super) fn paint(&self, device: &wgpu::Device, alpha_kind: u32, shared_surfaces: bool) -> Result<wgpu::ComputePipeline, String> {
        compile_brush_pipeline(device, "GPU paint pipeline", || {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some("tc_brush"),
                layout: Some(&self.layout),
                module: &self.shader,
                entry_point: Some("brush"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("alpha_kind", f64::from(alpha_kind)), ("shared_surfaces", f64::from(u8::from(shared_surfaces)))],
                    ..Default::default()
                },
                cache: None,
            })
        })
    }

    pub(super) fn smudge(&self, device: &wgpu::Device, alpha_kind: u32, shared_surfaces: bool) -> Result<SmudgePipelines, String> {
        super::smudge::check_limits(device)?;
        compile_brush_pipeline(device, "GPU smudge pipelines", || SmudgePipelines::new(device, &self.shader, &self.inputs, alpha_kind, shared_surfaces))
    }
}
