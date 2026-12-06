/// P4's own compute pipelines, created from the neighbourhood module.
#[derive(Clone)]
pub(in super::super) struct Pipelines {
    pub(super) prepare: wgpu::ComputePipeline,
    pub(super) apply: wgpu::ComputePipeline,
    pub(super) distance_rows: wgpu::ComputePipeline,
    pub(super) distance_columns: wgpu::ComputePipeline,
    pub(super) distance_edges: wgpu::ComputePipeline,
    pub(super) directional_trail: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(in super::super) fn new(pipeline: &dyn Fn(&'static str) -> wgpu::ComputePipeline) -> Self {
        Self {
            prepare: pipeline("box_family_prepare"),
            apply: pipeline("box_family_apply"),
            distance_rows: pipeline("distance_rows"),
            distance_columns: pipeline("distance_columns"),
            distance_edges: pipeline("distance_edges"),
            directional_trail: pipeline("directional_trail"),
        }
    }
}
