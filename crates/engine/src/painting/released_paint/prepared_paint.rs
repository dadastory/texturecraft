use super::{BrushTiles, Staging, TileImage};

pub struct PreparedPaint {
    pub(super) id: u64,
    pub(super) alpha: TileImage,
    pub(super) dirty: BrushTiles,
    pub(super) staging: Staging,
}
