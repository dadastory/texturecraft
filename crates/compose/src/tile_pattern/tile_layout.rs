use texturecraft_geom::glam::Vec2;

use super::TilePlacement;

/// Positions and search bounds shared by the CPU and GPU Tile Generator.
#[derive(Debug)]
pub struct TileLayout {
    pub amount: [u32; 2],
    pub reach: Vec2,
    pub line_shifts: Vec<f32>,
    /// Columns first, then rows, matching the generator's pattern order.
    pub placements: Vec<Option<TilePlacement>>,
}
