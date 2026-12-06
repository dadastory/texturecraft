use crate::RegionBake;

#[derive(Clone, Copy)]
pub(crate) struct BakeWindow<'a> {
    pub(crate) excluded_tiles: &'a [(u32, u32)],
    pub(crate) region: Option<RegionBake<'a>>,
    pub(crate) strip_texels: usize,
}
