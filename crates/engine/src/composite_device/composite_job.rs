use super::{Arc, AtomicBool, BakedMaps, ImageStore, Mesh, PixelStore, Project, UvGBuffer};

/// Texture set `ts` of `project` on `mesh`, with `gbuf` at the set's size, composited at the
/// set's size halved `shift` times (every 2^shift-th texel); display maps pad UV islands from
/// `padding` (coverage and radius in set texels) when given. The device stops before its next
/// composite once `cancel` is set (and answers a device error nobody waits for).
pub struct CompositeJob<'a> {
    pub project: &'a Project,
    pub ts: usize,
    pub pixels: &'a PixelStore,
    pub mesh: &'a Arc<Mesh>,
    pub gbuf: &'a Arc<UvGBuffer>,
    pub baked: &'a BakedMaps,
    pub images: &'a ImageStore,
    pub shift: u32,
    pub padding: Option<(&'a Arc<UvGBuffer>, u32)>,
    pub cancel: Option<&'a AtomicBool>,
}
