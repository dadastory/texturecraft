/// One chunk of a stamp's tiles with its bind groups
pub(super) struct StampChunk<'a> {
    pub(super) tiles: &'a [(u32, u32)],
    pub(super) inputs: wgpu::BindGroup,
    pub(super) deposit: (wgpu::BindGroup, wgpu::BindGroup),
    pub(super) output: &'a wgpu::Buffer,
}
