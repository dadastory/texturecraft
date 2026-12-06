/// A work budget the kernels run under (`NeighbourhoodGpu::budget`)
pub(super) struct Budget {
    pub(super) queue: wgpu::Queue,
    /// The apply and box pipelines' addresses: only their dispatches read their first row or
    /// line from `stage.z`
    pub(super) apply: usize,
    pub(super) box_blur: usize,
    pub(super) work_per_texel: u64,
    pub(super) limit: u64,
}
