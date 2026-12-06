use super::{Arc, BakedMaps, ImageStore, Mesh, PixelStore, Project, UvGBuffer};

/// What a preview composites: texture set `ts` of `project` on `mesh`, with `gbuf` at the set's
/// size, into maps of the set's size halved `shift` times (the compositor reads every
/// 2^shift-th texel); `padding` is the coverage and radius (set texels) the display maps pad
/// UV islands with
pub struct PreviewInputs<'a> {
    pub project: &'a Project,
    pub ts: usize,
    pub pixels: &'a PixelStore,
    pub mesh: &'a Arc<Mesh>,
    pub gbuf: &'a Arc<UvGBuffer>,
    pub baked: &'a BakedMaps,
    pub images: &'a ImageStore,
    pub shift: u32,
    pub padding: Option<(&'a Arc<UvGBuffer>, u32)>,
}
