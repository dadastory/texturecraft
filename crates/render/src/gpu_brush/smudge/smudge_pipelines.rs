use crate::cached_pipelines::CachedPipelines as _;

/// The smudge pipelines of one brush kernel (alpha kind, shared surfaces)
#[derive(Clone)]
pub(crate) struct SmudgePipelines {
    pub(in super::super) measure: wgpu::ComputePipeline,
    pub(in super::super) center: wgpu::ComputePipeline,
    pub(in super::super) resolve: wgpu::ComputePipeline,
    pub(in super::super) deposit: wgpu::ComputePipeline,
}

impl SmudgePipelines {
    pub(in super::super) fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        inputs: &wgpu::BindGroupLayout,
        alpha_kind: u32,
        shared_surfaces: bool,
    ) -> Self {
        let state = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("tc_smudge_state"), entries: &[crate::gpu_trace::storage(0, false)] });

        // The measure reads the brush's non-filterable float textures (depth, tip): an explicit layout
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tc_smudge_measure"),
            bind_group_layouts: &[Some(inputs), Some(&state)],
            immediate_size: 0,
        });
        let constants = [("alpha_kind", f64::from(alpha_kind)), ("shared_surfaces", f64::from(u8::from(shared_surfaces)))];
        let pipeline = |entry: &str, layout: Option<&wgpu::PipelineLayout>| {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some("tc_smudge"),
                layout,
                module: shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() },
                cache: None,
            })
        };
        Self {
            measure: pipeline("smudge_measure", Some(&layout)),
            center: pipeline("smudge_center", Some(&layout)),
            resolve: pipeline("smudge_resolve", None),
            deposit: pipeline("smudge_deposit", None),
        }
    }
}
