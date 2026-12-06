use super::{Arc, BrushSettings, Bvh, EyeDepth, ImageRes, Mesh, Stencil, TileImage, UvGBuffer};

#[derive(Clone)]
pub struct BrushSurface {
    pub mesh: Arc<Mesh>,
    pub bvh: Arc<Bvh>,
    pub uv: Arc<UvGBuffer>,
    pub material: usize,
    pub depth: Option<Arc<EyeDepth>>,
    pub settings: BrushSettings,
    pub alpha_image: Option<Arc<ImageRes>>,
    pub stencil: Option<Stencil>,
    pub limit: Option<(TileImage, bool)>,
    /// A clone stroke paints only where its source is read
    pub clone: Option<texturecraft_paint::CloneSource>,
    /// A smudge stroke drags its source's values stamp by stamp on the device
    pub smudge: Option<texturecraft_paint::SmudgeSource>,
}
