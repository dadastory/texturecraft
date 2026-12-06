use super::packages;

/// One chunk's banded inputs and its uniform words
pub(in super::super) struct BandInputs {
    pub(in super::super) surface: Option<wgpu::TextureView>,
    pub(in super::super) coverage: Option<wgpu::Buffer>,
    pub(in super::super) baked: Option<wgpu::TextureView>,
    pub(in super::super) words: [u32; 4],
}

impl BandInputs {
    /// The band uniform's words of whole inputs
    pub(in super::super) const WHOLE: [u32; 4] = [0; 4];

    pub(in super::super) fn write_uniform(words: [u32; 4], values: &mut [u32; packages::UNIFORM_WORDS]) {
        values[packages::INPUTS..packages::INPUTS + 4].copy_from_slice(&words);
    }
}
