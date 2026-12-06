use super::ImageRes;
use super::{Arc, BrushSettings, Bvh, CloneSource, EyeDepth, Mesh, SmudgeSource, Stencil, TileImage, UvGBuffer};

pub struct BrushInput {
    pub mesh: Arc<Mesh>,
    pub bvh: Arc<Bvh>,
    pub uv: Arc<UvGBuffer>,
    pub material: usize,
    pub depth: Option<Arc<EyeDepth>>,
    pub settings: BrushSettings,
    pub alpha_image: Option<Arc<ImageRes>>,
    pub stencil: Option<Stencil>,
    pub limit: Option<(TileImage, bool)>,
    /// A clone stroke paints only where its source is read, weighed by the source's coverage
    pub clone: Option<CloneSource>,
    /// A smudge stroke drags its source's values stamp by stamp
    pub smudge: Option<SmudgeSource>,
}
