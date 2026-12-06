use super::{FillCopy, MIN_CELL_SIZE, Mesh, ProjectorView, Vec2, Vec3};

/// What a projector depth grid rasterizes: the mesh's corners in the view and the grid laid over
/// them. The CPU raster ([`super::ProjectorDepth::build_for_copy`]) and the GPU compositor's
/// raster start from the same numbers.
#[derive(Clone, Debug)]
pub struct GridSetup {
    /// Each mesh corner in the view (across, up, nearness), None where the view has no point for it
    pub projected: Vec<Option<Vec3>>,
    /// The view point at the grid's lower corner
    pub origin: Vec2,
    /// One cell's size across and up in the view
    pub cell: Vec2,
    /// Cells across and up
    pub grid_side: usize,
    /// The mesh radius measured along the view's depth axis
    pub nearness_unit: f32,
}

impl GridSetup {
    /// The setup of `mesh` (placed by `copy`) in `view` at `grid_side` cells across; None when the
    /// view sees none of its corners.
    pub fn new(view: ProjectorView, mesh: &Mesh, copy: Option<FillCopy>, grid_side: usize) -> Option<Self> {
        let projected: Vec<_> = mesh.positions.iter().map(|&point| view.local(copy.map_or(point, |copy| copy.point(point)))).collect();
        let (min, max) = projected
            .iter()
            .flatten()
            .fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(lo, hi), view_point| (lo.min(view_point.truncate()), hi.max(view_point.truncate())));
        if min.x > max.x || min.y > max.y {
            return None;
        }

        let cell = ((max - min) / grid_side.max(1) as f32).max(Vec2::splat(MIN_CELL_SIZE));
        Some(Self { projected, origin: min, cell, grid_side, nearness_unit: view.unit() })
    }

    /// The triangles whose three corners the view sees, in mesh order
    pub fn triangles<'a>(&'a self, mesh: &'a Mesh) -> impl Iterator<Item = [Vec3; 3]> + 'a {
        mesh.indices.as_chunks::<3>().0.iter().filter_map(|indices| {
            let [a, b, c] = indices.map(|index| self.projected.get(index as usize).copied().flatten());
            Some([a?, b?, c?])
        })
    }
}
