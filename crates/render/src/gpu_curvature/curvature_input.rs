use super::SIZES;

pub(crate) struct CurvatureInput<'a> {
    /// Existing packed bake texture: the curvature scalar is f32 bits in its second word.
    pub(crate) baked: &'a wgpu::TextureView,
    pub(crate) bake_size: [u32; 2],
    /// One bit per working UV texel, each row starting on a new word. None means fully covered.
    pub(crate) coverage: Option<&'a wgpu::Buffer>,
    pub(crate) working_size: [u32; 2],
    pub(crate) needed: [bool; SIZES],
    /// The bake texels of one UV tile block (`bake_size` for a classic set)
    pub(crate) block: [u32; 2],
    /// A UV tile atlas's working block side and each block's tile scale, row by row, when a tile
    /// is smaller than its block (empty otherwise: the bake then covers what the working texels do)
    pub(crate) scales: (u32, &'a [f32]),
}
