/// Per texel the first entry + 1 (0: none) in a list of covering triangles: each entry is the
/// triangle (high bit on the texel's last entry) and the bits of its weights of vertices 1 and 2
#[derive(Clone)]
pub(in super::super) struct SurfaceCovers {
    pub(in super::super) first: wgpu::TextureView,
    pub(in super::super) entries: wgpu::Buffer,
}
