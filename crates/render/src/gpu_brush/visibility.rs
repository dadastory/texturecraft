pub(super) struct Visibility {
    pub(super) nodes: wgpu::Buffer,
    pub(super) triangles: wgpu::Buffer,
    pub(super) depth: wgpu::TextureView,
}
