/// A composited band as the compose pass left it in the working space
pub(super) struct GatheredBand<'a> {
    /// Texel of its first column and row, and its columns and rows
    pub(super) origin: [u32; 2],
    pub(super) size: [u32; 2],
    /// Texels per row of each plane, and words per plane
    pub(super) pitch: u32,
    pub(super) area: u32,
    /// Words of one slot
    pub(super) words: u32,
    /// Each kind's offset in words per texel and bytes per texel
    pub(super) kinds: &'a [Option<(u64, u32)>],
}
