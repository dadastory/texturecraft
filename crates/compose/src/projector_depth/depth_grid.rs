use super::{ProjectorView, Vec2};

/// A depth map's grid as the CPU reads it in [`super::ProjectorDepth::cover`], for the GPU compositor
#[derive(Clone, Copy, Debug)]
pub struct DepthGrid<'a> {
    /// The view the grid lies across
    pub view: ProjectorView,
    /// The view point at the grid's lower corner
    pub origin: Vec2,
    /// One cell's size across and up in the view
    pub cell: Vec2,
    /// Cells across and up
    pub grid_side: usize,
    /// The mesh radius measured along the view's depth axis
    pub nearness_unit: f32,
    /// Per cell, row by row from the lower corner: the nearest surface's nearness at the cell centre and its slope across and up (nearness -inf where no surface is)
    pub front: &'a [[f32; 3]],
    /// `cover`'s bias, slope bias limit and fade width, in mesh radii
    pub bias: f32,
    pub max_slope_bias: f32,
    pub fade: f32,
}
