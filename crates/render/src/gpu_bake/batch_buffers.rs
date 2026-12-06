pub(super) struct BatchBuffers {
    pub(super) items: wgpu::Buffer,
    pub(super) results: wgpu::Buffer,
    pub(super) staging: wgpu::Buffer,
    pub(super) params: wgpu::Buffer,
    pub(super) bind: wgpu::BindGroup,
}
