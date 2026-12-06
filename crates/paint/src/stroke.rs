//! From pointer samples to stamps: picking, lazy mouse, spacing along the surface, stamp
//! frames, jitter and symmetry.

use serde::{Deserialize, Serialize};
use texturecraft_geom::glam::{Mat3, Quat, Vec2, Vec3};
use texturecraft_geom::{Bvh, Mesh, OrbitCamera, surface_at};
use texturecraft_texel::noise::pcg3d;

use crate::brush::{Alignment, BrushSettings};
use crate::stamp_source::StampSource;

/// Scene access for picking.
pub struct PickCtx<'a> {
    pub mesh: &'a Mesh,
    pub bvh: &'a Bvh,
    pub camera: &'a OrbitCamera,
    /// Viewport size in pixels.
    pub viewport: Vec2,
}

/// A point on the mesh under the cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceHit {
    pub pos: Vec3,
    pub nrm: Vec3,
    pub tri: u32,
    pub uv: Vec2,
    pub material: usize,
    pub screen: Vec2,
}

/// Pick the mesh at a viewport pixel (origin top-left).
pub fn pick(ctx: &PickCtx, screen: Vec2) -> Option<SurfaceHit> {
    pick_filtered(ctx, screen, &|_| true)
}

/// Pick the nearest triangle accepted by `filter` at a viewport pixel.
pub fn pick_filtered(ctx: &PickCtx, screen: Vec2, filter: &dyn Fn(u32) -> bool) -> Option<SurfaceHit> {
    let vp = ctx.viewport.max(Vec2::ONE);
    let ndc = Vec2::new(screen.x / vp.x * 2.0 - 1.0, 1.0 - screen.y / vp.y * 2.0);
    let ray = ctx.camera.ray(ndc, vp.x / vp.y);
    let hit = ctx.bvh.closest_filtered(ray.origin, ray.dir, f32::MAX, filter)?;
    let s = surface_at(ctx.mesh, hit.tri, hit.u, hit.v)?;
    Some(SurfaceHit { pos: s.pos, nrm: s.nrm, tri: hit.tri, uv: s.uv, material: ctx.mesh.material_of(hit.tri as usize).unwrap_or(0), screen })
}

/// Viewport pixel of world point `p`, or None behind the camera
fn to_screen(ctx: &PickCtx, p: Vec3) -> Option<Vec2> {
    let aspect = ctx.viewport.x.max(1.0) / ctx.viewport.y.max(1.0);
    ctx.camera.project(p, aspect).map(|ndc| Vec2::new((ndc.x * 0.5 + 0.5) * ctx.viewport.x, (0.5 - ndc.y * 0.5) * ctx.viewport.y))
}

/// The surface point nearest to `p` within `max_dist`, independent of any view (`screen` is zero)
pub fn nearest_surface_filtered(mesh: &Mesh, bvh: &Bvh, point: Vec3, max_dist: f32, filter: &dyn Fn(u32) -> bool) -> Option<SurfaceHit> {
    let hit = bvh.nearest(point, max_dist, filter)?;
    let surface = surface_at(mesh, hit.tri, hit.u, hit.v)?;

    Some(SurfaceHit {
        pos: surface.pos,
        nrm: surface.nrm,
        tri: hit.tri,
        uv: surface.uv,
        material: mesh.material_of(hit.tri as usize).unwrap_or(0),
        screen: Vec2::ZERO,
    })
}

/// Random channels of a stamp's jitters (each draws its own number from the stamp's seed)
const JITTER_ANGLE: u32 = 1;
const JITTER_SIZE: u32 = 2;
const JITTER_ACROSS: u32 = 3;
const JITTER_ALONG: u32 = 4;
const JITTER_FLOW: u32 = 5;

/// Full angle jitter turns a stamp this far either way (degrees)
const HALF_TURN_DEGREES: f32 = 180.0;

/// Smallest size jitter leaves a stamp, as a fraction of its radius
const MIN_JITTERED_SIZE: f32 = 0.05;

/// One brush dab in world space
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    pub center: Vec3,
    pub normal: Vec3,
    pub tangent: Vec3,
    pub bitangent: Vec3,
    pub radius: f32,
    pub flow: f32,
    pub hardness: f32,
    /// Half-depth of the stamp volume relative to the radius
    pub depth: f32,
    /// Varies procedural alphas per stamp
    pub seed: u32,
    /// A symmetry copy's way back to its source: it paints where the source would, mirrored
    pub source: Option<StampSource>,
}

impl Stamp {
    /// Conservative radius multiplier covering the corners of a rotated square dab.
    pub const PLANAR_RADIUS_SCALE: f32 = 1.42;

    /// World-space half-extents of the volume tested by the stamp rasterizers.
    pub fn world_extent(&self) -> Vec3 {
        // Project the tangent-plane disk of radius sqrt(2) and the normal slab onto each world axis
        let squared = self.tangent * self.tangent + self.bitangent * self.bitangent;
        let planar = Vec3::new(squared.x.sqrt(), squared.y.sqrt(), squared.z.sqrt());
        (planar * Self::PLANAR_RADIUS_SCALE + self.normal.abs() * self.depth) * self.radius
    }
}

/// An in-progress stroke.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub settings: BrushSettings,
    /// Brush radius in world units at full pressure.
    pub radius: f32,
    center: Vec3,
    last: Option<SurfaceHit>,
    distance_since_stamp: f32,
    lazy: Option<Vec2>,
    count: u32,
    last_direction: Option<Vec3>,
    /// Every stamp emitted so far (for replay, inspect and tests).
    pub stamps: Vec<Stamp>,
}

/// Distances along a segment of length `len` at which stamps sit: `first`, then every `step`, up to
/// the end. Every stamp of a long segment is yielded; the walk only ends early where a step no
/// longer moves the distance (far beyond any mesh) and could never reach the end.
fn stamp_distances(first: f32, len: f32, step: f32) -> impl Iterator<Item = f32> {
    std::iter::successors(Some(first), move |distance| Some(distance + step).filter(|next| next > distance)).take_while(move |distance| *distance <= len)
}

fn rand01(n: u32, k: u32) -> f32 {
    pcg3d(n, k, 0x5EED)[0] as f32 / u32::MAX as f32
}

impl Stroke {
    pub fn new(settings: &BrushSettings, mesh: &Mesh) -> Stroke {
        let s = settings.sanitized();
        let (lo, hi) = mesh.bounds();
        let diag = (hi - lo).length().max(1e-4);
        Stroke {
            radius: s.size * diag,
            settings: s,
            center: (lo + hi) * 0.5,
            last: None,
            distance_since_stamp: 0.0,
            lazy: None,
            count: 0,
            last_direction: None,
            stamps: Vec::new(),
        }
    }

    /// Feed a pointer position (pixels) with pen pressure (1 for a mouse). Returns new stamps.
    pub fn add(&mut self, ctx: &PickCtx, screen: Vec2, pressure: f32) -> Vec<Stamp> {
        if self.last.is_some_and(|last| !last.screen.is_finite()) {
            // Reset before applying the lazy mouse when the previous point cannot project
            self.lift();
        }

        let mut sample = screen;
        let drag_radius_px = self.settings.lazy;
        if drag_radius_px > 0.0 {
            let anchor = *self.lazy.get_or_insert(screen);
            let offset = screen - anchor;
            let distance_px = offset.length();
            let dragged = if distance_px > drag_radius_px { anchor + offset * (1.0 - drag_radius_px / distance_px) } else { anchor };
            self.lazy = Some(dragged);
            if self.last.is_some() && dragged == anchor {
                return Vec::new();
            }

            sample = dragged;
        }

        let mut stamps = Vec::new();
        self.feed(ctx, sample, pressure, 0, &mut stamps);
        self.finish(stamps)
    }

    /// Feed a point already on the surface that the view cannot see (a 3D path sample on the
    /// far side, painted where it lies rather than where the view sees it): stamps between
    /// samples snap to the nearest surface. The caller rasterizes these stamps without view culling.
    /// Returns new stamps.
    pub fn add_surface(&mut self, ctx: &PickCtx, hit: SurfaceHit, pressure: f32) -> Vec<Stamp> {
        let radius = self.radius_at(ctx, hit.pos, pressure);

        // A later screen sample resumes from this projection or starts a run if it is missing
        let hit = SurfaceHit { screen: to_screen(ctx, hit.pos).unwrap_or(Vec2::NAN), ..hit };
        self.lazy = hit.screen.is_finite().then_some(hit.screen);

        // A point on the chord is at most half its length from one of the surface endpoints
        let half_chord = self.last.map_or(0.0, |last| last.pos.distance(hit.pos) * 0.5);
        let snap_reach = (radius * 2.0).max(half_chord + radius);
        let mut stamps = Vec::new();
        self.advance(ctx, hit, radius, &mut stamps, |point| nearest_surface_filtered(ctx.mesh, ctx.bvh, point, snap_reach, &|_| true), true);
        self.finish(stamps)
    }

    /// The next point starts a new run: the curve left the surface in between
    pub fn lift(&mut self) {
        self.last = None;
        self.lazy = None;
    }

    /// Add symmetry copies and retain the resulting stamps for the stroke.
    fn finish(&mut self, originals: Vec<Stamp>) -> Vec<Stamp> {
        if !self.settings.symmetry.any() {
            self.stamps.extend_from_slice(&originals);
            return originals;
        }

        let mut stamps = Vec::with_capacity(originals.len() * 2);
        for stamp in originals {
            stamps.push(stamp);
            stamps.extend(self.mirrors(&stamp));
        }

        self.stamps.extend_from_slice(&stamps);
        stamps
    }

    /// The stamp radius at `pos` under `pressure`, scaled by its distance from the camera for a screen-space brush
    fn radius_at(&self, ctx: &PickCtx, pos: Vec3, pressure: f32) -> f32 {
        // Keeps the screen-space scale finite with the camera on its target
        const MIN_CAMERA_DISTANCE: f32 = 1e-4;

        let radius = self.radius * self.settings.pressure_size(pressure);
        if self.settings.screen_space { radius * (pos.distance(ctx.camera.eye()) / ctx.camera.distance.max(MIN_CAMERA_DISTANCE)) } else { radius }
    }

    fn feed(&mut self, ctx: &PickCtx, screen: Vec2, pressure: f32, subdivision_depth: u32, stamps: &mut Vec<Stamp>) {
        const MAX_SUBDIVISION_DEPTH: u32 = 4;
        const MAX_SUBDIVISIONS: u32 = 64;
        const SUBDIVIDE_RADIUS_MULTIPLIER: f32 = 4.0;
        const SNAP_RADIUS_MULTIPLIER: f32 = 2.0;

        let Some(hit) = pick(ctx, screen) else {
            self.last = None;
            return;
        };

        let radius = self.radius_at(ctx, hit.pos, pressure);
        if let Some(last) = self.last {
            let distance = hit.pos.distance(last.pos);
            if distance > SUBDIVIDE_RADIUS_MULTIPLIER * radius && subdivision_depth < MAX_SUBDIVISION_DEPTH {
                // Resample in screen space to follow the surface across a silhouette
                let subdivisions = ((distance / radius).ceil() as u32).clamp(2, MAX_SUBDIVISIONS);
                for index in 1..=subdivisions {
                    let sample = last.screen + (screen - last.screen) * (index as f32 / subdivisions as f32);
                    self.feed(ctx, sample, pressure, subdivision_depth + 1, stamps);
                }

                return;
            }
        }

        self.advance(
            ctx,
            hit,
            radius,
            stamps,
            |point| to_screen(ctx, point).and_then(|screen| pick(ctx, screen)).filter(|hit| hit.pos.distance(point) < radius * SNAP_RADIUS_MULTIPLIER),
            false,
        );
    }

    /// Stamp every spacing step from the last hit to `hit`, each snapped to the surface by
    /// `snap`. Hidden runs orient camera-aligned stamps toward the sampled surface.
    fn advance(&mut self, ctx: &PickCtx, hit: SurfaceHit, radius: f32, out: &mut Vec<Stamp>, snap: impl Fn(Vec3) -> Option<SurfaceHit>, hidden: bool) {
        const MIN_STEP_WORLD: f32 = 1e-6;
        const MIN_MOVEMENT_WORLD: f32 = 1e-9;

        let Some(last) = self.last else {
            out.push(self.stamp(ctx, &hit, radius, hidden));
            self.last = Some(hit);
            self.distance_since_stamp = 0.0;
            return;
        };

        let segment = hit.pos - last.pos;
        let length = segment.length();
        if length < MIN_MOVEMENT_WORLD {
            return;
        }

        let step = (self.settings.spacing * 2.0 * radius).max(MIN_STEP_WORLD);
        self.last_direction = Some(segment / length);

        // A walk that ended early can carry more than one step of distance into the next segment
        let mut first = step - self.distance_since_stamp;
        if first < 0.0 {
            first = first.rem_euclid(step);
        }

        let mut last_stamp = first - step;
        for offset in stamp_distances(first, length, step) {
            let point = last.pos + segment * (offset / length);
            let surface = snap(point).unwrap_or(SurfaceHit { pos: point, ..hit });
            out.push(self.stamp(ctx, &surface, radius, hidden));
            last_stamp = offset;
        }

        self.distance_since_stamp = length - last_stamp;
        self.last = Some(hit);
    }

    /// The next stamp at `hit`: oriented to the surface or the camera, then jittered
    fn stamp(&mut self, ctx: &PickCtx, hit: &SurfaceHit, radius: f32, hidden: bool) -> Stamp {
        let settings = &self.settings;
        let seed = self.count;
        self.count = self.count.wrapping_add(1);
        let jitter = |channel: u32, amount: f32| if amount > 0.0 { (rand01(seed, channel) * 2.0 - 1.0) * amount } else { 0.0 };

        // Frame: the normal, and an up direction from the camera or the stroke's path
        let forward = ctx.camera.forward();
        let normal = match settings.alignment {
            Alignment::Tangent => hit.nrm,
            // Use the camera axis from the side that faces the hidden surface
            Alignment::Camera if hidden && hit.nrm.dot(forward) > 0.0 => forward,
            Alignment::Camera => -forward,
        };
        let camera_up = {
            let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
            right.cross(forward)
        };
        let up_source = if settings.follow_path { self.last_direction.unwrap_or(camera_up) } else { camera_up };
        let up = (up_source - normal * normal.dot(up_source)).try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());
        let unturned_tangent = up.cross(normal).try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());

        // Jitter: angle, size, position and flow
        let angle = (settings.angle + jitter(JITTER_ANGLE, settings.jitter_angle) * HALF_TURN_DEGREES).to_radians();
        let turn = Quat::from_axis_angle(normal, angle);
        let tangent = turn * unturned_tangent;
        let bitangent = normal.cross(tangent);
        let jittered_radius = radius * (1.0 + jitter(JITTER_SIZE, settings.jitter_size)).max(MIN_JITTERED_SIZE);
        let offset = (tangent * jitter(JITTER_ACROSS, 1.0) + bitangent * jitter(JITTER_ALONG, 1.0)) * settings.jitter_position * radius;
        let flow = (settings.flow * (1.0 - jitter(JITTER_FLOW, settings.jitter_flow).abs())).clamp(0.0, 1.0);

        Stamp {
            center: hit.pos + offset,
            normal,
            tangent,
            bitangent,
            radius: jittered_radius,
            flow,
            hardness: settings.hardness,
            depth: settings.depth,
            seed,
            source: None,
        }
    }

    /// Mirror copies of a stamp for the enabled symmetry axes, then radial copies of it and its mirrors
    fn mirrors(&self, stamp: &Stamp) -> Vec<Stamp> {
        let symmetry = self.settings.symmetry;
        if !symmetry.any() {
            return Vec::new();
        }

        let origin = symmetry.origin(self.center);
        let mut copies = Vec::new();
        let mut maps = Vec::new();
        for sign in symmetry.mirror_signs().skip(1) {
            let normal = stamp.normal * sign;
            let tangent = stamp.tangent * sign;
            let map = Mat3::from_diagonal(sign);
            let source = Some(StampSource { origin, to_source: map.transpose() });
            copies.push(Stamp { center: origin + (stamp.center - origin) * sign, normal, tangent, bitangent: normal.cross(tangent), source, ..*stamp });
            maps.push(map);
        }

        if symmetry.radial_on() {
            let axis = symmetry.radial_axis();
            let to_turn: Vec<(Stamp, Mat3)> = std::iter::once((*stamp, Mat3::IDENTITY)).chain(copies.iter().copied().zip(maps)).collect();

            for copy in 1..symmetry.radial {
                let turn = Quat::from_axis_angle(axis, symmetry.radial_angle(copy));
                copies.extend(to_turn.iter().map(|(base, map)| Stamp {
                    center: origin + turn * (base.center - origin),
                    normal: turn * base.normal,
                    tangent: turn * base.tangent,
                    bitangent: turn * base.bitangent,
                    source: Some(StampSource { origin, to_source: (Mat3::from_quat(turn) * *map).transpose() }),
                    ..*base
                }));
            }
        }

        copies
    }

    /// The center of the mesh the stroke paints, which the symmetry planes are measured from
    pub fn center(&self) -> Vec3 {
        self.center
    }

    pub fn last_hit(&self) -> Option<SurfaceHit> {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use texturecraft_geom::primitives;

    fn ctx_parts() -> (Mesh, Bvh, OrbitCamera) {
        let m = primitives::sphere(1.0, 64, 32);
        let b = Bvh::new(&m);
        let mut c = OrbitCamera::default();
        c.pitch = 0.0;
        c.frame(Vec3::splat(-1.0), Vec3::splat(1.0));
        (m, b, c)
    }

    /// A far-side surface point (stored on a surface the view cannot see) and its hit
    fn far_side_hit(mesh: &Mesh, bvh: &Bvh, camera: &OrbitCamera) -> SurfaceHit {
        let far_side = camera.forward().normalize();
        nearest_surface_filtered(mesh, bvh, far_side, 0.1, &|_| true).unwrap()
    }

    /// After a hidden surface point, a distant screen sample resamples from where that point
    /// projects, not from the viewport origin (which would paint across the model)
    #[test]
    fn a_screen_sample_after_a_hidden_point_resamples_from_where_it_projects() {
        let (mesh, bvh, camera) = ctx_parts();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut stroke = Stroke::new(&BrushSettings { size: 0.01, ..BrushSettings::default() }, &mesh);
        assert!(!stroke.add_surface(&context, far_side_hit(&mesh, &bvh, &camera), 1.0).is_empty());

        // Move along the same screen row as the hidden point's projection
        let stamps = stroke.add(&context, Vec2::new(300.0, 200.0), 1.0);

        assert!(!stamps.is_empty(), "the visible point is painted");
        assert!(stamps.iter().all(|stamp| stamp.center.y.abs() < 0.1), "every stamp stays on the row between the two points");
    }

    /// With the lazy mouse on, a screen sample after a hidden point trails from where that point
    /// projects, not from the last visible sample (which would paint back across the model)
    #[test]
    fn the_lazy_mouse_follows_a_hidden_run() {
        let (mesh, bvh, camera) = ctx_parts();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut stroke = Stroke::new(&BrushSettings { size: 0.01, lazy: 100.0, ..BrushSettings::default() }, &mesh);
        assert!(!stroke.add(&context, Vec2::new(300.0, 200.0), 1.0).is_empty(), "the first visible sample paints");

        // The hidden point projects to the view center
        assert!(!stroke.add_surface(&context, far_side_hit(&mesh, &bvh, &camera), 1.0).is_empty());

        // The next pointer sample is within the lazy radius of the hidden point
        let stamps = stroke.add(&context, Vec2::new(120.0, 200.0), 1.0);

        assert!(stamps.is_empty(), "the lazy mouse waits at the hidden point's projection");
    }

    /// With the lazy mouse on, the first screen sample after a hidden point that does not project
    /// (behind the camera) starts a new run and paints, instead of being held back
    #[test]
    fn a_screen_sample_after_a_point_behind_the_camera_starts_a_new_run() {
        let (mesh, bvh, mut camera) = ctx_parts();
        camera.distance = 0.7;
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::splat(400.0) };
        let mut stroke = Stroke::new(&BrushSettings { lazy: 100.0, ..BrushSettings::default() }, &mesh);
        let behind = nearest_surface_filtered(&mesh, &bvh, Vec3::Z, 0.1, &|_| true).unwrap();
        assert!(to_screen(&context, behind.pos).is_none());

        stroke.add_surface(&context, behind, 1.0);
        let visible = stroke.add(&context, Vec2::splat(200.0), 1.0);

        assert!(!visible.is_empty(), "the visible sample paints");
    }

    /// Hidden stamps between two distant surface points stay on the curved surface, not on the
    /// chord between them
    #[test]
    fn hidden_stamps_between_distant_points_stay_on_the_surface() {
        let (mesh, bvh, camera) = ctx_parts();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut stroke = Stroke::new(&BrushSettings { size: 0.003, ..BrushSettings::default() }, &mesh);
        let on_sphere = |point: Vec3| nearest_surface_filtered(&mesh, &bvh, point.normalize(), 0.1, &|_| true).unwrap();
        let start = on_sphere(Vec3::new(0.3, 0.0, -1.0));
        let end = on_sphere(Vec3::new(-0.3, 0.0, -1.0));

        // This chord leaves the sphere by more than two brush radii
        stroke.add_surface(&context, start, 1.0);
        let stamps = stroke.add_surface(&context, end, 1.0);

        assert!(stamps.len() > 10, "the run is stamped: {}", stamps.len());
        assert!(stamps.iter().all(|stamp| (stamp.center.length() - 1.0).abs() < 0.01), "a stamp is off the surface");
    }

    #[test]
    fn a_long_run_stamps_to_its_end_and_the_next_segment_goes_on_from_there() {
        let mesh = primitives::plane(2.0, 1);
        let bvh = Bvh::new(&mesh);
        let camera = OrbitCamera::default();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::splat(400.0) };
        let settings = BrushSettings { size: 0.0005, spacing: 0.01, ..BrushSettings::default() };
        let mut stroke = Stroke::new(&settings, &mesh);
        let hit = |x| nearest_surface_filtered(&mesh, &bvh, Vec3::new(x, 0.0, 0.0), 0.01, &|_| true).unwrap();
        let join = hit(0.2);
        stroke.add_surface(&context, hit(-0.6), 1.0);

        let long = stroke.add_surface(&context, join, 1.0);
        let next = stroke.add_surface(&context, hit(0.25), 1.0);

        let spacing = long.windows(2).map(|pair| pair[0].center.distance(pair[1].center)).fold(0.0, f32::max);

        assert!(long.last().is_some_and(|stamp| join.pos.x - stamp.center.x <= spacing * 1.01), "the first segment is stamped all the way to its end");
        assert!(!next.is_empty(), "the next segment still paints");
        assert!(next.iter().all(|stamp| stamp.center.x >= join.pos.x - 1e-6), "the next segment never backtracks");
    }

    /// After a lift (a gap in the curve), the next run starts at its own sample, not at the
    /// lazy mouse position left by the previous run
    #[test]
    fn a_lift_resets_the_lazy_mouse() {
        let (mesh, bvh, camera) = ctx_parts();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut stroke = Stroke::new(&BrushSettings { lazy: 100.0, ..BrushSettings::default() }, &mesh);
        stroke.add_surface(&context, far_side_hit(&mesh, &bvh, &camera), 1.0);
        stroke.lift();
        let target = pick(&context, Vec2::new(250.0, 200.0)).unwrap().pos;
        let stamps = stroke.add(&context, Vec2::new(250.0, 200.0), 1.0);

        assert!(stamps.first().is_some_and(|stamp| stamp.center.distance(target) < 0.01), "the run starts at its sample");
    }

    /// A camera-aligned stamp on a surface the view cannot see faces that surface's side
    #[test]
    fn a_hidden_camera_aligned_stamp_faces_its_surface() {
        let (mesh, bvh, camera) = ctx_parts();
        let context = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut stroke = Stroke::new(&BrushSettings { alignment: Alignment::Camera, ..BrushSettings::default() }, &mesh);
        let hit = far_side_hit(&mesh, &bvh, &camera);
        let stamps = stroke.add_surface(&context, hit, 1.0);

        assert!(stamps.first().is_some_and(|stamp| stamp.normal.dot(hit.nrm) > 0.0), "the stamp faces the far-side surface");

        // A visible camera-aligned stamp still faces the camera
        let mut stroke = Stroke::new(&BrushSettings { alignment: Alignment::Camera, ..BrushSettings::default() }, &mesh);
        let visible = stroke.add(&context, Vec2::new(200.0, 200.0), 1.0);

        assert!(visible.first().is_some_and(|stamp| stamp.normal.dot(camera.forward()) < 0.0), "a visible stamp faces the camera");
    }

    #[test]
    fn a_long_segment_is_stamped_all_the_way_to_its_end() {
        let (len, step) = (10.0, 1e-4);

        let distances: Vec<f32> = stamp_distances(step, len, step).collect();

        assert!(distances.len() > 20_000, "far more stamps than a per-segment bound would allow");
        assert!(len - distances.last().copied().unwrap_or(0.0) <= step * 2.0, "the last stamp sits at the end of the segment");
        assert!(distances.windows(2).all(|pair| pair[1] > pair[0]));
    }

    #[test]
    fn a_step_too_small_to_move_the_distance_ends_the_walk() {
        assert_eq!(stamp_distances(1e8, 1e9, 1e-6).count(), 1);
    }

    #[test]
    fn spacing_controls_stamp_count() {
        let (m, b, c) = ctx_parts();
        let ctx = PickCtx { mesh: &m, bvh: &b, camera: &c, viewport: Vec2::new(400.0, 400.0) };
        let count = |spacing: f32| {
            let mut s = Stroke::new(&BrushSettings { spacing, ..BrushSettings::default() }, &m);
            let mut n = 0;
            for i in 0..=40 {
                n += s.add(&ctx, Vec2::new(150.0 + i as f32 * 2.5, 200.0), 1.0).len();
            }
            n
        };
        let dense = count(0.05);
        let sparse = count(0.5);
        assert!(dense > sparse * 5, "{dense} vs {sparse}");
        assert!(sparse >= 2);
    }

    #[test]
    fn misses_produce_nothing_and_stamps_lie_on_the_surface() {
        let (m, b, c) = ctx_parts();
        let ctx = PickCtx { mesh: &m, bvh: &b, camera: &c, viewport: Vec2::new(400.0, 400.0) };
        let mut s = Stroke::new(&BrushSettings::default(), &m);
        assert!(s.add(&ctx, Vec2::new(2.0, 2.0), 1.0).is_empty());
        let st = s.add(&ctx, Vec2::new(200.0, 200.0), 1.0);
        assert_eq!(st.len(), 1);
        assert!((st[0].center.length() - 1.0).abs() < 0.01);
        assert!((st[0].tangent.dot(st[0].normal)).abs() < 1e-4);
    }

    #[test]
    fn symmetry_mirrors_stamps() {
        let (m, b, c) = ctx_parts();
        let ctx = PickCtx { mesh: &m, bvh: &b, camera: &c, viewport: Vec2::new(400.0, 400.0) };
        let mut st = BrushSettings::default();
        st.symmetry.x = true;
        let mut s = Stroke::new(&st, &m);
        let out = s.add(&ctx, Vec2::new(250.0, 200.0), 1.0);
        assert_eq!(out.len(), 2);
        assert!((out[0].center.x + out[1].center.x).abs() < 1e-4);

        st.symmetry.y = true;
        st.symmetry.z = true;
        let mut s = Stroke::new(&st, &m);
        assert_eq!(s.add(&ctx, Vec2::new(250.0, 180.0), 1.0).len(), 8);
    }

    #[test]
    fn symmetry_mirrors_about_the_moved_plane() {
        let (mesh, bvh, camera) = ctx_parts();
        let ctx = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut settings = BrushSettings::default();
        settings.symmetry.x = true;
        settings.symmetry.offset = [0.25, 0.0, 0.0];
        let mut stroke = Stroke::new(&settings, &mesh);
        let stamps = stroke.add(&ctx, Vec2::new(250.0, 200.0), 1.0);
        assert_eq!(stamps.len(), 2, "one stamp and its copy");
        let (painted, copy) = (stamps[0], stamps[1]);

        // Mirrored about x = 0.25 instead of the mesh center (x = 0)
        assert!((painted.center.x + copy.center.x - 0.5).abs() < 1e-4, "{} {}", painted.center, copy.center);
        assert!((painted.center.y - copy.center.y).abs() < 1e-4 && (painted.center.z - copy.center.z).abs() < 1e-4);
    }

    #[test]
    fn default_symmetry_copies_match_the_mesh_centered_formula_bit_for_bit() {
        let (mesh, bvh, camera) = ctx_parts();
        let ctx = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut settings = BrushSettings::default();
        settings.symmetry = crate::brush::Symmetry { x: true, y: true, radial: 3, axis: 1, ..settings.symmetry };
        let mut stroke = Stroke::new(&settings, &mesh);
        let stamps = stroke.add(&ctx, Vec2::new(250.0, 180.0), 1.0);

        // Copies as painting computed them before the plane could move: mirrors, then radial turns of each
        let (lo, hi) = mesh.bounds();
        let center = (lo + hi) * 0.5;
        let source = stamps[0].center;
        let mirrored = [Vec3::new(-1.0, 1.0, 1.0), Vec3::new(1.0, -1.0, 1.0), Vec3::new(-1.0, -1.0, 1.0)].map(|sign| center + (source - center) * sign);
        let to_turn: Vec<Vec3> = std::iter::once(source).chain(mirrored).collect();
        let turned = (1..3u8).flat_map(|copy| {
            let turn = Quat::from_axis_angle(Vec3::Y, f32::from(copy) * std::f32::consts::TAU / 3.0);
            to_turn.iter().map(move |point| center + turn * (*point - center)).collect::<Vec<_>>()
        });
        let expected: Vec<Vec3> = mirrored.into_iter().chain(turned).collect();

        let copies: Vec<Vec3> = stamps[1..].iter().map(|stamp| stamp.center).collect();
        assert_eq!(copies, expected);
    }

    #[test]
    fn a_zero_angle_span_paints_no_radial_copies() {
        let (mesh, bvh, camera) = ctx_parts();
        let ctx = PickCtx { mesh: &mesh, bvh: &bvh, camera: &camera, viewport: Vec2::new(400.0, 400.0) };
        let mut settings = BrushSettings::default();
        settings.symmetry.radial = 6;
        settings.symmetry.angle_span = 0.0;
        let mut stroke = Stroke::new(&settings, &mesh);

        // Six copies with no angle between them would all paint over the stroke
        assert_eq!(stroke.add(&ctx, Vec2::new(250.0, 180.0), 1.0).len(), 1);
    }

    #[test]
    fn radial_symmetry_spreads_copies_around_the_axis() {
        let (m, b, c) = ctx_parts();
        let ctx = PickCtx { mesh: &m, bvh: &b, camera: &c, viewport: Vec2::new(400.0, 400.0) };
        let mut st = BrushSettings::default();
        st.symmetry.radial = 4;
        let mut s = Stroke::new(&st, &m);
        let out = s.add(&ctx, Vec2::new(250.0, 180.0), 1.0);
        assert_eq!(out.len(), 4);
        // Same height and distance from the Y axis, a quarter turn apart: they sum to the axis.
        let sum = out.iter().fold(Vec3::ZERO, |a, x| a + x.center);
        assert!(sum.x.abs() < 1e-3 && sum.z.abs() < 1e-3, "{sum}");
        assert!(out.iter().all(|x| (x.center.y - out[0].center.y).abs() < 1e-4 && (x.normal.dot(x.tangent)).abs() < 1e-4));
        // With mirror X as well: each mirror is spread too.
        st.symmetry.x = true;
        let mut s = Stroke::new(&st, &m);
        assert_eq!(s.add(&ctx, Vec2::new(250.0, 180.0), 1.0).len(), 8);
        // Out-of-range settings are clamped.
        st.symmetry = crate::brush::Symmetry { radial: 200, axis: 9, ..st.symmetry };
        let clean = st.sanitized().symmetry;
        assert_eq!((clean.radial, clean.axis), (32, 2));
    }
}
