/// One symmetry copy's own alpha and carried values
pub(super) struct Lane {
    pub(super) alpha: wgpu::Texture,
    pub(super) scalars: wgpu::Texture,
    pub(super) colors: wgpu::Texture,
}
