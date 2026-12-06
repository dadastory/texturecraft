//! The depth map of a planar or warp projection: the surface nearest its projector across its view, for depth culling

use std::sync::Arc;

use texturecraft_core::Projection;
use texturecraft_geom::Mesh;
use texturecraft_geom::glam::{Vec2, Vec3};

use texturecraft_core::FillSymmetry;

use crate::fill_copies::FillCopies;
use crate::fill_copy::FillCopy;
use crate::organic::smoothstep;
use crate::projector_view::ProjectorView;

/// The nearest surface in each cell of a grid across a projector's view
pub struct ProjectorDepth {
    view: ProjectorView,
    /// The view point at the grid's lower corner
    origin: Vec2,
    grid_side: usize,
    /// One cell's size across and up in the view
    cell: Vec2,
    /// The mesh radius measured along the view's depth axis
    nearness_unit: f32,
    /// Per cell: the nearness of the nearest surface at the cell centre and its slope across and up (nearness -inf where no surface is)
    front: Vec<[f32; 3]>,
}

/// The smallest grid cell across and up, so a flat view still divides
pub const MIN_CELL_SIZE: f32 = 1e-6;

/// A cell centre this close outside a triangle's edge (as a share of its area) still counts as inside, so shared edges leave no gaps
pub const EDGE_TOLERANCE: f32 = 1e-6;

mod depth_grid;
mod grid_setup;

pub use depth_grid::DepthGrid;
pub use grid_setup::GridSetup;

impl ProjectorDepth {
    /// The bytes its grid holds
    pub(crate) fn bytes(&self) -> usize {
        self.front.len().saturating_mul(size_of::<[f32; 3]>())
    }

    /// The grid as `cover` reads it.
    pub fn grid(&self) -> DepthGrid<'_> {
        DepthGrid {
            view: self.view,
            origin: self.origin,
            cell: self.cell,
            grid_side: self.grid_side,
            nearness_unit: self.nearness_unit,
            front: &self.front,
            bias: BIAS,
            max_slope_bias: MAX_SLOPE_BIAS,
            fade: FADE,
        }
    }

    /// The depth maps of a fill's symmetry copies (one per copy, None where a copy sees nothing),
    /// sharing one grid's storage as the CPU evaluator does.
    pub fn build_copies(view: ProjectorView, mesh: &Mesh, symmetry: &FillSymmetry, center: Vec3, radius: f32) -> Vec<Option<ProjectorDepth>> {
        let copies = FillCopies::new(symmetry, center, center, radius);
        let count = symmetry.copies() as usize;
        let grid_side = copy_grid_side(count);
        (0..count).map(|index| Self::build_for_copy(view, mesh, Some(copies.copy(index as u32)), grid_side)).collect()
    }

    /// What [`Self::build_copies`] rasterizes per copy, at its grid side
    pub fn copy_setups(view: ProjectorView, mesh: &Mesh, symmetry: &FillSymmetry, center: Vec3, radius: f32) -> Vec<Option<GridSetup>> {
        let copies = FillCopies::new(symmetry, center, center, radius);
        let count = symmetry.copies() as usize;
        let grid_side = copy_grid_side(count);
        (0..count).map(|index| GridSetup::new(view, mesh, Some(copies.copy(index as u32)), grid_side)).collect()
    }

    /// Build the depth map of a borrowed mesh, if the projection uses depth culling.
    pub fn of(mesh: &Mesh, bounds: (Vec3, Vec3), projection: &Projection) -> Option<Arc<ProjectorDepth>> {
        let view = ProjectorView::of(projection, bounds)?;
        Self::build(view, mesh).map(Arc::new)
    }

    /// Rasterize the mesh in this view on the full grid.
    pub fn build(view: ProjectorView, mesh: &Mesh) -> Option<ProjectorDepth> {
        Self::build_for_copy(view, mesh, None, GRID_SIDE)
    }

    /// [`Self::build`] for one copy of a fill (`copy` places the mesh), on a grid of `grid_side` cells across.
    pub fn build_for_copy(view: ProjectorView, mesh: &Mesh, copy: Option<FillCopy>, grid_side: usize) -> Option<Self> {
        if grid_side == 0 {
            return None;
        }

        let setup = GridSetup::new(view, mesh, copy, grid_side)?;
        let front = vec![[f32::NEG_INFINITY, 0.0, 0.0]; grid_side * grid_side];
        let mut depth = ProjectorDepth { view, origin: setup.origin, grid_side, cell: setup.cell, nearness_unit: setup.nearness_unit, front };
        for triangle in setup.triangles(mesh) {
            depth.raster(triangle);
        }

        Some(depth)
    }

    /// Keep `triangle` where it is nearer than what a cell holds
    fn raster(&mut self, triangle: [Vec3; 3]) {
        let [a, b, c] = triangle;
        let (edge_ab, edge_ac) = (b - a, c - a);
        let determinant = edge_ab.x * edge_ac.y - edge_ab.y * edge_ac.x;
        if !determinant.is_finite() || determinant.abs() < MIN_SCREEN_AREA {
            // An edge-on triangle covers no cells
            return;
        }

        let slope = Vec2::new((edge_ab.z * edge_ac.y - edge_ac.z * edge_ab.y) / determinant, (edge_ab.x * edge_ac.z - edge_ac.x * edge_ab.z) / determinant)
            .clamp(Vec2::splat(-MAX_SLOPE), Vec2::splat(MAX_SLOPE));

        // Evaluate coverage at cell centres
        let [pa, pb, pc] = triangle.map(|corner| (corner.truncate() - self.origin) / self.cell);
        let (lo, hi) = (pa.min(pb).min(pc), pa.max(pb).max(pc));
        let first_cell = |position: f32| (position - 0.5).ceil().clamp(0.0, self.grid_side as f32) as usize;
        let end_cell = |position: f32| ((position - 0.5).floor() + 1.0).clamp(0.0, self.grid_side as f32) as usize;
        let (x0, x1, y0, y1) = (first_cell(lo.x), end_cell(hi.x), first_cell(lo.y), end_cell(hi.y));

        let area = edge(pa, pb, pc);
        for y in y0..y1 {
            for x in x0..x1 {
                let cell_centre = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let inside = [edge(pb, pc, cell_centre), edge(pc, pa, cell_centre), edge(pa, pb, cell_centre)]
                    .iter()
                    .all(|weight| weight * area.signum() >= -EDGE_TOLERANCE * area.abs());
                if !inside {
                    continue;
                }

                let near = a.z + slope.dot(self.origin + cell_centre * self.cell - a.truncate());
                if let Some(cell) = self.front.get_mut(y * self.grid_side + x)
                    && near > cell[0]
                {
                    *cell = [near, slope.x, slope.y];
                }
            }
        }
    }

    /// How much depth culling with `hardness` leaves of a projection at world point `p`: 0 behind the surface nearest the projector, 1 on it or where nothing is in front
    pub fn cover(&self, position: Vec3, hardness: f32) -> f32 {
        // Keep the layer visible when a hand-edited hardness is invalid
        if !hardness.is_finite() {
            return 1.0;
        }

        let Some(view_point) = self.view.local(position) else { return 1.0 };
        let at = (view_point.truncate() - self.origin) / self.cell;
        if !(at.x >= 0.0 && at.y >= 0.0 && at.x <= self.grid_side as f32 && at.y <= self.grid_side as f32) {
            return 1.0;
        }

        let (x, y) = ((at.x as usize).min(self.grid_side - 1), (at.y as usize).min(self.grid_side - 1));
        let Some(&[near, across, up]) = self.front.get(y * self.grid_side + x).filter(|cell| cell[0].is_finite()) else { return 1.0 };

        // Extend the cell's plane to avoid culling a surface against itself
        let centre = self.origin + (Vec2::new(x as f32, y as f32) + 0.5) * self.cell;
        let slope = Vec2::new(across, up);
        let behind = near + slope.dot(view_point.truncate() - centre) - view_point.z;
        let unit = self.nearness_unit;

        // Add slope bias for curvature across adjacent triangles
        let bias = BIAS * unit + (slope.abs() * self.cell).element_sum().min(MAX_SLOPE_BIAS * unit);
        let width = (1.0 - hardness.clamp(0.0, 1.0)) * FADE * unit;
        if width <= f32::EPSILON {
            return f32::from(u8::from(behind <= bias));
        }

        1.0 - smoothstep(bias, bias + width, behind)
    }
}

/// Twice the signed area of triangle `a`, `b`, `q`
fn edge(a: Vec2, b: Vec2, q: Vec2) -> f32 {
    (b - a).perp_dot(q - a)
}

/// Cells across and up the grid
pub const GRID_SIDE: usize = 512;

/// Cells across and up each copy's grid when `count` symmetry copies share one grid's storage
pub fn copy_grid_side(count: usize) -> usize {
    (GRID_SIDE * GRID_SIDE / count.max(1)).isqrt()
}

/// A triangle flatter than this on screen is seen edge on
pub const MIN_SCREEN_AREA: f32 = 1e-12;

/// Steepest surface slope kept, in nearness per view unit
pub const MAX_SLOPE: f32 = 1e4;

/// How far behind the nearest surface a point may sit and keep everything, in mesh radii
pub const BIAS: f32 = 0.002;

/// Most the slope adds to the bias, in mesh radii
pub const MAX_SLOPE_BIAS: f32 = 0.05;

/// How far behind the nearest surface culling fades out at hardness 0, in mesh radii
pub const FADE: f32 = 0.1;

#[cfg(test)]
mod tests {
    use super::*;
    use texturecraft_core::{Projector, UvTransform};

    /// Two squares facing +Z, one at z = `front` covering x 0..1, one at z = `back` covering x -1..1
    fn two_squares(front: f32, back: f32) -> Mesh {
        let positions = vec![
            Vec3::new(0.0, -1.0, front),
            Vec3::new(1.0, -1.0, front),
            Vec3::new(1.0, 1.0, front),
            Vec3::new(0.0, 1.0, front),
            Vec3::new(-1.0, -1.0, back),
            Vec3::new(1.0, -1.0, back),
            Vec3::new(1.0, 1.0, back),
            Vec3::new(-1.0, 1.0, back),
        ];
        Mesh { positions, indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7], ..Mesh::default() }
    }

    fn planar_z(on: bool, hardness: f32) -> Projection {
        let mut projector = Projector::depth_culled();
        projector.depth.on = on;
        projector.depth.hardness = hardness;
        Projection::Planar { scale: 1.0, axis: 2, offset: [0.0; 3], uv: UvTransform::default(), projector, placed: None }
    }

    /// The grid the GPU compositor reads is the one `cover` reads, and the copy maps are the
    /// ones fill symmetry builds.
    #[test]
    fn the_read_accessors_expose_the_grid_cover_reads() {
        let mesh = two_squares(0.5, -0.5);
        let projection = planar_z(true, 1.0);
        let depth = ProjectorDepth::of(&mesh, mesh.bounds(), &projection).unwrap();
        let grid = depth.grid();
        assert_eq!(grid.front.len(), grid.grid_side * grid.grid_side);
        assert_eq!((grid.origin, grid.cell, grid.nearness_unit), (depth.origin, depth.cell, depth.nearness_unit));
        assert!(grid.front.iter().any(|cell| cell[0].is_finite()));
        let view = ProjectorView::of(&projection, mesh.bounds()).unwrap();
        let symmetry = texturecraft_core::FillSymmetry { on: true, ..texturecraft_core::FillSymmetry::OFF };
        let copies = ProjectorDepth::build_copies(view, &mesh, &symmetry, Vec3::ZERO, 1.0);
        assert_eq!(copies.len(), symmetry.copies() as usize);
        let Some(crate::fill_depth::FillDepth::Copies(maps)) = crate::fill_depth::FillDepth::build(&mesh, (view, Some((symmetry, Vec3::ZERO, 1.0)))) else {
            panic!("symmetry builds one map per copy")
        };

        for (built, expected) in copies.iter().zip(maps.iter()) {
            assert_eq!(built.as_ref().map(|depth| depth.front.clone()), expected.as_ref().map(|depth| depth.front.clone()));
        }
    }

    #[test]
    fn surfaces_behind_others_are_culled_and_the_nearest_keeps_everything() {
        let mesh = two_squares(0.5, -0.5);
        let bounds = mesh.bounds();
        let depth = ProjectorDepth::build(ProjectorView::of(&planar_z(true, 1.0), bounds).unwrap(), &mesh).unwrap();

        assert_eq!(depth.cover(Vec3::new(0.5, 0.3, 0.5), 1.0), 1.0, "the front square");
        assert_eq!(depth.cover(Vec3::new(0.5, 0.3, -0.5), 1.0), 0.0, "the back square behind it");
        assert_eq!(depth.cover(Vec3::new(-0.5, 0.3, -0.5), 1.0), 1.0, "the back square where nothing is in front");
        let soft = depth.cover(Vec3::new(0.5, 0.3, 0.5 - 0.01), 0.0);
        assert!(soft > 0.0 && soft < 1.0, "a soft cull fades just behind the front: {soft}");
        assert!(ProjectorView::of(&planar_z(false, 1.0), bounds).is_none(), "off, there is nothing to build");
    }

    #[test]
    fn folding_positive_depth_stretch_preserves_soft_culling() {
        let mesh = two_squares(0.5, -0.5);
        let bounds = mesh.bounds();
        let mut projector = Projector::depth_culled();
        projector.scale[2] = 2.0;
        projector.depth.hardness = 0.0;
        let stretched = Projection::Planar { scale: 1.0, axis: 2, offset: [0.0; 3], uv: UvTransform::default(), projector, placed: None };
        let placed = crate::axis_frame::placed_from_axis(&stretched, bounds).unwrap();
        let axis_depth = ProjectorDepth::of(&mesh, bounds, &stretched).unwrap();
        let placed_depth = ProjectorDepth::of(&mesh, bounds, &placed).unwrap();
        let just_behind = Vec3::new(0.5, 0.3, 0.44);

        let before = axis_depth.cover(just_behind, 0.0);
        let after = placed_depth.cover(just_behind, 0.0);

        assert!(before > 0.0 && before < 1.0 && (before - after).abs() < 1e-4, "axis {before}, placed {after}");
    }

    #[test]
    fn the_upper_right_grid_boundary_can_be_depth_culled() {
        let mesh = two_squares(0.5, -0.5);
        let depth = ProjectorDepth::of(&mesh, mesh.bounds(), &planar_z(true, 1.0)).unwrap();

        assert_eq!(depth.cover(Vec3::new(1.0, 1.0, -0.5), 1.0), 0.0);
    }

    /// A mesh of many large overlapping triangles keeps the full grid, as the GPU raster does
    #[test]
    fn many_overlapping_triangles_keep_the_full_grid() {
        let mut mesh = two_squares(0.5, -0.5);
        mesh.indices = [4, 5, 6, 4, 6, 7].repeat(300);
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);

        let depth = ProjectorDepth::of(&mesh, mesh.bounds(), &planar_z(true, 1.0)).unwrap();

        assert_eq!(depth.grid_side, GRID_SIDE);
        assert_eq!(depth.cover(Vec3::new(0.5, 0.3, -0.5), 1.0), 0.0, "the front square drawn last still culls");
    }

    #[test]
    fn a_nan_hardness_culls_nothing() {
        let mesh = two_squares(0.5, -0.5);
        let depth = ProjectorDepth::build(ProjectorView::of(&planar_z(true, 1.0), mesh.bounds()).unwrap(), &mesh).unwrap();

        let behind = depth.cover(Vec3::new(0.5, 0.3, -0.5), f32::NAN);

        assert_eq!(behind, 1.0, "a hand-edited NaN hardness keeps the back square visible");
    }

    #[test]
    fn interleaved_meshes_keep_their_own_projector_depth() {
        let mut mesh = two_squares(0.5, -0.5);

        // Add enough unused vertices for the old sample to skip the changed edge
        mesh.positions.resize(200, Vec3::ZERO);
        let mut edited = mesh.clone();
        for right in [1, 2] {
            edited.positions[right].x = 0.5;
        }
        assert_eq!(mesh.bounds(), edited.bounds());

        let proj = planar_z(true, 1.0);
        let behind_the_cut = Vec3::new(0.75, 0.3, -0.5);
        let bounds = mesh.bounds();
        assert_eq!(ProjectorDepth::of(&mesh, bounds, &proj).unwrap().cover(behind_the_cut, 1.0), 0.0);

        let rebuilt = ProjectorDepth::of(&edited, bounds, &proj).unwrap();
        assert_eq!(rebuilt.cover(behind_the_cut, 1.0), 1.0, "nothing is in front there any more");
    }

    #[test]
    fn a_slanted_surface_is_never_behind_itself() {
        let positions = vec![Vec3::new(-1.0, -1.0, -0.9), Vec3::new(1.0, -1.0, 0.9), Vec3::new(1.0, 1.0, 0.9), Vec3::new(-1.0, 1.0, -0.9)];
        let mesh = Mesh { positions, indices: vec![0, 1, 2, 0, 2, 3], ..Mesh::default() };
        let depth = ProjectorDepth::build(ProjectorView::of(&planar_z(true, 1.0), mesh.bounds()).unwrap(), &mesh).unwrap();
        for i in 0..1000 {
            let (x, y) = ((i as f32 * 0.618).fract() * 1.98 - 0.99, (i as f32 * 0.377).fract() * 1.98 - 0.99);

            assert_eq!(depth.cover(Vec3::new(x, y, x * 0.9), 1.0), 1.0, "{x} {y}");
        }
    }
}
