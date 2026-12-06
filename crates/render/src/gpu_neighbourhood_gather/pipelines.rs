/// P5's own compute pipelines, created from the neighbourhood module.
#[derive(Clone)]
pub(in super::super) struct Pipelines {
    /// Anisotropic Kuwahara's structure tensor: each texel's ellipse frame.
    pub(super) kuwahara_frame: wgpu::ComputePipeline,
    /// Color Match's mean: each row's sums, then the rows' total.
    pub(super) color_match_rows: wgpu::ComputePipeline,
    pub(super) color_match_total: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(in super::super) fn new(pipeline: &dyn Fn(&'static str) -> wgpu::ComputePipeline) -> Self {
        Self {
            kuwahara_frame: pipeline("gather_kuwahara_frame"),
            color_match_rows: pipeline("gather_color_match_rows"),
            color_match_total: pipeline("gather_color_match_total"),
        }
    }
}
