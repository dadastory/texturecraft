use super::{QuickMaskAlpha, TileImage};

pub struct QuickMaskOverlay {
    pub mask: TileImage,
    pub inverted: bool,
    pub stroke: Option<(QuickMaskAlpha, f32, bool)>,
}
