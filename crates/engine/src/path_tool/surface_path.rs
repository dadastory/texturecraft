use std::collections::BTreeSet;

use texturecraft_geom::glam::{Vec2, Vec3};
use texturecraft_paint::{PickCtx, SurfaceHit, nearest_surface_filtered, pick_filtered, spline_segments_3d_stream, spline_segments_stream};

use super::{MIN_BRUSH_SCALE, SurfaceSample, to_pixels};

/// Finest world-space sample spacing as a share of the mesh diagonal.
const MIN_SURFACE_STEP_SHARE: f32 = 1e-4;
/// Maximum snap distance as a share of the diagonal, allowing chords through the mesh.
const SURFACE_SNAP_SHARE: f32 = 0.5;
/// Tolerance for roundoff in projection, ray picking and surface interpolation.
const PICK_ROUNDOFF: f32 = 32.0 * f32::EPSILON;

/// A 3D path sampled on screen or in world space, depending on its endpoints.
pub(super) struct SurfacePath<'a> {
    context: PickCtx<'a>,
    points: &'a [Vec3],
    corners: &'a [bool],
    closed: bool,
    hidden_materials: &'a BTreeSet<usize>,
    screen: Vec<Vec2>,
    visible: Vec<bool>,
    diagonal: f32,
}

impl<'a> SurfacePath<'a> {
    pub(super) fn new(context: PickCtx<'a>, points: &'a [Vec3], corners: &'a [bool], closed: bool, hidden_materials: &'a BTreeSet<usize>) -> Self {
        let mut path = Self { context, points, corners, closed, hidden_materials, screen: Vec::new(), visible: Vec::new(), diagonal: 0.0 };

        let aspect = path.context.viewport.x.max(1.0) / path.context.viewport.y.max(1.0);
        let camera = path.context.camera;
        let eye = camera.eye();
        let world_scale = eye.abs().max_element().max(camera.distance);
        let view_projection = camera.view_proj(aspect);
        let inverse_view_projection = view_projection.inverse();
        let forward = camera.forward();
        let project = |point: Vec3| {
            let clip = view_projection * point.extend(1.0);
            (clip.w > super::MIN_PROJECTIVE_W).then(|| clip.truncate().truncate() / clip.w)
        };

        // Give missing projections a neighbor's coordinate for the screen-space tangents
        let mut last_screen = points.iter().find_map(|&point| project(point)).map(|ndc| to_pixels(ndc, path.context.viewport)).unwrap_or_default();
        path.screen.reserve_exact(points.len());
        path.visible.reserve_exact(points.len());
        for &point in points {
            let projected = project(point);
            let tolerance = PICK_ROUNDOFF * world_scale.max(point.abs().max_element());

            // Aim at the stored point from the near plane to avoid grazing-angle projection error
            let visible = projected.is_some_and(|ndc| {
                let near = inverse_view_projection * ndc.extend(0.0).extend(1.0);
                let origin = near.truncate() / near.w;
                let to_point = point - origin;
                let distance = to_point.length();
                let Some(direction) = to_point.try_normalize().filter(|direction| direction.dot(forward) > 0.0) else { return false };

                path.context
                    .bvh
                    .closest_filtered(origin, direction, distance + tolerance, &|triangle| path.triangle_visible(triangle))
                    .is_some_and(|hit| hit.t >= distance - tolerance)
            });
            last_screen = projected.map_or(last_screen, |ndc| to_pixels(ndc, path.context.viewport));
            path.screen.push(last_screen);
            path.visible.push(visible);
        }

        if !path.all_visible() {
            let (bounds_min, bounds_max) = path.context.mesh.bounds();
            path.diagonal = (bounds_max - bounds_min).length();
        }

        path
    }

    pub(super) fn all_visible(&self) -> bool {
        self.visible.iter().all(|visible| *visible)
    }

    pub(super) fn first(&self) -> Option<SurfaceSample> {
        let world = !*self.visible.first()? || self.visible.get(1) == Some(&false);
        Some(self.control_sample(0, world))
    }

    pub(super) fn segments(&self, step_px: f32) -> impl Iterator<Item = (bool, impl Iterator<Item = SurfaceSample> + '_)> + '_ {
        let camera = self.context.camera;
        let half_height = camera.distance * (camera.fov.clamp(5.0, 150.0).to_radians() * 0.5).tan();
        let step_world = step_px * 2.0 * half_height / self.context.viewport.y.max(1.0);
        let finest = self.diagonal.max(MIN_BRUSH_SCALE) * MIN_SURFACE_STEP_SHARE;
        let step_world = if step_world.is_finite() { step_world.max(finest) } else { finest };

        spline_segments_stream(&self.screen, self.corners, self.closed, step_px)
            .zip(spline_segments_3d_stream(self.points, self.corners, self.closed, step_world))
            .enumerate()
            .map(move |(index, (screen_samples, world_samples))| {
                let end = if index + 1 == self.points.len() { 0 } else { index + 1 };
                let world = !(self.visible[index] && self.visible[end]);

                // Flatten only the selected iterator to avoid evaluating unused curve samples
                let screen = (!world).then_some(screen_samples).into_iter().flatten().map(SurfaceSample::Screen);
                let surface = world.then_some(world_samples).into_iter().flatten().map(|point| SurfaceSample::World(self.snap(point)));
                (world, screen.chain(surface))
            })
    }

    pub(super) fn position(&self, sample: SurfaceSample) -> Option<Vec3> {
        match sample {
            SurfaceSample::Screen(screen) => self.pick(screen).map(|hit| hit.pos),
            SurfaceSample::World(hit) => hit.map(|hit| hit.pos),
        }
    }

    pub(super) fn control_sample(&self, index: usize, world: bool) -> SurfaceSample {
        if world { SurfaceSample::World(self.snap(self.points[index])) } else { SurfaceSample::Screen(self.screen[index]) }
    }

    fn pick(&self, screen: Vec2) -> Option<SurfaceHit> {
        pick_filtered(&self.context, screen, &|triangle| self.triangle_visible(triangle))
    }

    fn snap(&self, point: Vec3) -> Option<SurfaceHit> {
        nearest_surface_filtered(self.context.mesh, self.context.bvh, point, self.diagonal * SURFACE_SNAP_SHARE, &|triangle| self.triangle_visible(triangle))
    }

    fn triangle_visible(&self, triangle: u32) -> bool {
        self.hidden_materials.is_empty() || !self.hidden_materials.contains(&self.context.mesh.material_of(triangle as usize).unwrap_or(0))
    }
}
