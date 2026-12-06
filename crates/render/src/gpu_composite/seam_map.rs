/// A display map the seam copy writes
pub(crate) struct SeamMap<'a> {
    pub(crate) texture: &'a wgpu::Texture,
    /// The components of the map that take the source's value
    pub(crate) components: wgpu::ColorWrites,
    /// Whether the map multiplies the source's occlusion channel by the padding texel's own bake
    pub(crate) multiplies: bool,
    /// Where the map's words lie in a texel's words of the composite's output, for a reduced display's sources
    pub(crate) first_word: u32,
}
