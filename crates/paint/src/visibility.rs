//! Which surface points the paint camera can see: an eye-distance buffer rendered once at the
//! start of a stroke, on the GPU (`texturecraft_render::gpu_eye_depth`) or here in software.

use std::ops::RangeInclusive;

use rayon::prelude::*;
use texturecraft_geom::glam::{Mat4, Vec2, Vec3, Vec4};
use texturecraft_geom::{Mesh, NO_TRI, OrbitCamera};

const BAND: usize = 16;

/// Clip-space w below which a vertex counts as behind the camera.
pub const MIN_CLIP_W: f32 = 1e-5;

/// Screen area (pixels squared) below which a triangle is skipped as degenerate.
pub const MIN_SCREEN_AREA: f32 = 1e-9;

/// How far outside a triangle (in barycentric weight) a pixel center may lie and still count, closing seams between neighbours.
const EDGE_TOLERANCE: f32 = 1e-4;

/// [`EyeDepth::bias`] as a fraction of the scene radius.
const BIAS_PER_RADIUS: f32 = 0.004;

/// Extra tolerance for depth variation across a coarse screen pixel.
const DISTANCE_TOLERANCE_FRACTION: f32 = 0.002;

/// Query points closer to the camera plane cannot be projected reliably.
const MIN_QUERY_CLIP_W: f32 = 1e-6;

/// Distance from the eye to the nearest surface per screen pixel (f32::MAX where empty).
#[derive(Clone, Debug)]
pub struct EyeDepth {
    pub width: u32,
    pub height: u32,
    pub view_proj: Mat4,
    pub eye: Vec3,
    /// Parallel direction toward the camera in an orthographic view.
    pub orthographic_to_eye: Option<Vec3>,
    pub dist: Vec<f32>,
    /// The nearest triangle per screen pixel ([`NO_TRI`] where empty); empty unless rendered with [`EyeDepth::render_with_triangles`].
    pub triangle: Vec<u32>,
    /// Tolerance in world units (≈ 0.4% of the scene radius).
    pub bias: f32,
}

/// Where `position` lands in a `size` pixel view through `view_proj` (origin top-left), or None behind the camera.
pub fn screen_point(view_proj: Mat4, position: Vec3, size: Vec2) -> Option<Vec2> {
    let clip = view_proj * position.extend(1.0);
    (clip.w > MIN_CLIP_W).then(|| Vec2::new(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5) * size)
}

mod depth_raster;
pub use depth_raster::DepthRaster;

/// The error for a `width × height` visibility buffer that does not fit in memory
fn out_of_memory(width: u32, height: u32) -> String {
    format!("Not enough memory for a {width} x {height} visibility buffer")
}

impl EyeDepth {
    /// Rasterize `mesh` seen by `camera` into a `width × height` buffer (a side of zero counts as one pixel), without [`EyeDepth::triangle`].
    pub fn render(mesh: &Mesh, camera: &OrbitCamera, width: u32, height: u32) -> EyeDepth {
        Self::render_filtered(mesh, camera, width, height, |_| true)
    }

    /// Render the camera's depth using only the mesh triangles accepted by `include`.
    pub fn render_filtered(mesh: &Mesh, camera: &OrbitCamera, width: u32, height: u32, include: impl Fn(usize) -> bool) -> EyeDepth {
        Self::rasterize(mesh, camera, width, height, false, include)
    }

    /// [`EyeDepth::render`] that also records the nearest triangle per pixel in [`EyeDepth::triangle`].
    pub fn render_with_triangles(mesh: &Mesh, camera: &OrbitCamera, width: u32, height: u32) -> EyeDepth {
        Self::rasterize(mesh, camera, width, height, true, |_| true)
    }

    /// The eye-distance buffer, plus the nearest triangle per pixel when `record_triangles` is
    /// set; running out of memory aborts like any allocation ([`EyeDepth::try_rasterize`] returns it).
    pub fn rasterize(mesh: &Mesh, camera: &OrbitCamera, width: u32, height: u32, record_triangles: bool, include: impl Fn(usize) -> bool) -> EyeDepth {
        Self::try_rasterize(mesh, camera, width, height, record_triangles, include).unwrap_or_else(|_| {
            let texels = (width.max(1) as usize).saturating_mul(height.max(1) as usize);
            std::alloc::handle_alloc_error(std::alloc::Layout::array::<f32>(texels).unwrap_or(std::alloc::Layout::new::<Self>()))
        })
    }

    /// Build brush visibility or a triangle selection buffer, returning an error if it cannot fit.
    pub fn try_rasterize(
        mesh: &Mesh,
        camera: &OrbitCamera,
        width: u32,
        height: u32,
        record_triangles: bool,
        include: impl Fn(usize) -> bool,
    ) -> Result<EyeDepth, String> {
        let raster = DepthRaster::new(mesh, camera, width, height, record_triangles)?;
        let (width, height) = (raster.width, raster.height);
        let out_of_memory = || out_of_memory(width, height);
        let pixel_count = (width as usize).checked_mul(height as usize).ok_or_else(out_of_memory)?;
        let mut dist = Vec::new();
        dist.try_reserve_exact(pixel_count).map_err(|_| out_of_memory())?;
        let mut triangle = Vec::new();
        if record_triangles {
            triangle.try_reserve_exact(pixel_count).map_err(|_| out_of_memory())?;
            triangle.resize(pixel_count, NO_TRI);
        }
        dist.resize(pixel_count, f32::MAX);

        let size = Vec2::new(width as f32, height as f32);
        let (screen, vertex_depth, depth_range, edge_tolerance) = (&raster.screen, &raster.vertex_depth, &raster.depth_range, raster.edge_tolerance);

        // Bin each triangle into the bands of rows it covers
        let band_count = (height as usize).div_ceil(BAND);
        let mut bands = Vec::new();
        bands.try_reserve_exact(band_count).map_err(|_| out_of_memory())?;
        bands.resize_with(band_count, Vec::new);
        for triangle in 0..mesh.triangle_count() {
            if !include(triangle) {
                continue;
            }

            let Some([first, second, third]) = mesh.tri(triangle) else { continue };
            let (Some(Some(first)), Some(Some(second)), Some(Some(third))) = (screen.get(first), screen.get(second), screen.get(third)) else { continue };

            let top = first.y.min(second.y).min(third.y).floor().max(0.0);
            let bottom = first.y.max(second.y).max(third.y).ceil().min(size.y);
            if bottom <= top || !top.is_finite() || !bottom.is_finite() {
                continue;
            }

            let (first_band, last_band) = (top as usize / BAND, (bottom as usize).saturating_sub(1) / BAND);
            for band in bands.iter_mut().take(last_band + 1).skip(first_band) {
                band.try_reserve(1).map_err(|_| out_of_memory())?;
                band.push(triangle as u32);
            }
        }

        let band_len = BAND.min(height as usize) * width as usize;
        let mut triangle_bands = Vec::new();
        triangle_bands.try_reserve_exact(band_count).map_err(|_| out_of_memory())?;
        triangle_bands.extend(triangle.chunks_mut(band_len).map(Some));
        triangle_bands.resize_with(band_count, || None);
        dist.par_chunks_mut(band_len).zip(triangle_bands.into_par_iter()).enumerate().for_each(|(band, (band_dist, mut band_triangles))| {
            let first_row = band * BAND;
            let row_count = band_dist.len() / width as usize;
            for &candidate in bands.get(band).map(Vec::as_slice).unwrap_or(&[]) {
                let Some(corners) = mesh.tri(candidate as usize) else { continue };
                let [first, second, third] = corners;
                let (Some(Some(first_point)), Some(Some(second_point)), Some(Some(third_point))) = (screen.get(first), screen.get(second), screen.get(third))
                else {
                    continue;
                };

                let corner_depth = corners.map(|vertex| vertex_depth.get(vertex).copied().unwrap_or(f32::MAX));
                let area = (*second_point - *first_point).perp_dot(*third_point - *first_point);
                if area.abs() < MIN_SCREEN_AREA {
                    continue;
                }

                let low = first_point.min(*second_point).min(*third_point).floor();
                let high = first_point.max(*second_point).max(*third_point).ceil();
                let (left, right) = (low.x.max(0.0) as usize, (high.x.min(size.x) as usize).min(width as usize));
                let (top, bottom) = (low.y.max(first_row as f32) as usize, high.y.min((first_row + row_count) as f32) as usize);
                for row in top.max(first_row)..bottom {
                    for column in left..right {
                        let sample = Vec2::new(column as f32 + 0.5, row as f32 + 0.5);
                        let first_weight = (*third_point - *second_point).perp_dot(sample - *second_point) / area;
                        let second_weight = (*first_point - *third_point).perp_dot(sample - *third_point) / area;
                        let third_weight = 1.0 - first_weight - second_weight;
                        if first_weight < -edge_tolerance || second_weight < -edge_tolerance || third_weight < -edge_tolerance {
                            continue;
                        }

                        let depth = first_weight * corner_depth[0] + second_weight * corner_depth[1] + third_weight * corner_depth[2];
                        let at = (row - first_row) * width as usize + column;
                        if let Some(slot) = band_dist.get_mut(at)
                            && depth_range.contains(&depth)
                            && depth < *slot
                        {
                            *slot = depth;
                            if let Some(nearest) = band_triangles.as_deref_mut().and_then(|triangles| triangles.get_mut(at)) {
                                *nearest = candidate;
                            }
                        }
                    }
                }
            }

            // Convert only the winning depths to eye distances for brush visibility queries
            for (row, distances) in band_dist.chunks_mut(width as usize).enumerate() {
                for (column, distance) in distances.iter_mut().enumerate().filter(|(_, distance)| **distance != f32::MAX) {
                    *distance = raster.distance(column, first_row + row, *distance);
                }
            }
        });

        Ok(raster.finish(dist, triangle))
    }

    /// Whether a world point is visible (not hidden behind other geometry, inside the view).
    pub fn visible(&self, point: Vec3) -> bool {
        self.visibility(point).0
    }

    /// Whether a world point inside the view lies no farther than the farthest surface in its
    /// pixel's neighbourhood, or has an empty pixel beside it: then the buffer alone can't tell
    /// whether it is hidden (on a surface turned far from the camera, neighbouring pixels of the
    /// same surface are much nearer, and where such a surface ends between pixel centres its edge
    /// lies beyond every finite neighbour), while a point behind every surface all around it is
    /// hidden for sure.
    pub fn uncertain(&self, point: Vec3) -> bool {
        self.visibility(point).1
    }

    /// Reuse the same depth neighbourhood for the fast and exact-test gates.
    pub(crate) fn visibility(&self, point: Vec3) -> (bool, bool) {
        let Some((near, far, has_empty)) = self.neighbourhood(point) else { return (false, false) };

        let distance = point.distance(self.eye);
        let visible = distance <= near + self.bias;
        let uncertain = has_empty || (far < f32::MAX && distance <= far + self.tolerance(far));

        (visible, uncertain)
    }

    /// Allowance at an eye distance: a bias that grows with distance (depth buffer resolution).
    fn tolerance(&self, distance: f32) -> f32 {
        self.bias + distance * DISTANCE_TOLERANCE_FRACTION
    }

    /// The nearest and farthest surface among the pixel a point lands in and its neighbours (f32::MAX
    /// for both where they are all empty), and whether any of those pixels is empty, or None
    /// outside the view or behind the camera.
    fn neighbourhood(&self, point: Vec3) -> Option<(f32, f32, bool)> {
        let clip = self.view_proj * point.extend(1.0);
        if clip.w <= MIN_QUERY_CLIP_W {
            return None;
        }

        let (nx, ny) = (clip.x / clip.w, clip.y / clip.w);
        if nx.abs() > 1.0 || ny.abs() > 1.0 {
            return None;
        }

        let x = (((nx * 0.5 + 0.5) * self.width as f32) as u32).min(self.width - 1);
        let y = (((0.5 - ny * 0.5) * self.height as f32) as u32).min(self.height - 1);
        let (mut near, mut far, mut has_empty) = (f32::MAX, f32::MIN, false);
        for row in y.saturating_sub(1)..=y.saturating_add(1).min(self.height - 1) {
            for column in x.saturating_sub(1)..=x.saturating_add(1).min(self.width - 1) {
                if let Some(&surface_distance) = self.dist.get(row as usize * self.width as usize + column as usize) {
                    near = near.min(surface_distance);
                    if surface_distance < f32::MAX {
                        far = far.max(surface_distance);
                    } else {
                        has_empty = true;
                    }
                }
            }
        }

        Some((near, if far == f32::MIN { f32::MAX } else { far }, has_empty))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use texturecraft_geom::primitives;

    #[test]
    fn foreground_depth_outside_bias_needs_an_exact_test() {
        let depth = EyeDepth {
            width: 3,
            height: 3,
            view_proj: Mat4::IDENTITY,
            eye: Vec3::new(0.0, 0.0, 10.0),
            orthographic_to_eye: None,
            dist: vec![9.985; 9],
            triangle: Vec::new(),
            bias: 0.005,
        };

        assert_eq!(depth.visibility(Vec3::ZERO), (false, true));
    }

    #[test]
    fn an_unaddressable_visibility_buffer_returns_an_error() {
        let mesh = Mesh::default();
        let camera = OrbitCamera::default();

        for record_triangles in [false, true] {
            let result = EyeDepth::try_rasterize(&mesh, &camera, u32::MAX, u32::MAX, record_triangles, |_| true);

            assert!(result.unwrap_err().contains("visibility buffer"));
        }
    }

    #[test]
    fn the_buffer_follows_the_requested_size_of_a_very_wide_view() {
        let mesh = primitives::sphere(1.0, 16, 8);
        let camera = OrbitCamera::default();
        let (width, height) = (8200, 2);

        let depth = EyeDepth::render(&mesh, &camera, width, height);

        assert_eq!((depth.width, depth.height), (width, height));
        assert_eq!(depth.dist.len(), width as usize * height as usize);
    }

    #[test]
    fn front_of_sphere_is_visible_back_is_not() {
        let mesh = primitives::sphere(1.0, 64, 32);
        let mut camera = OrbitCamera { yaw: 0.0, pitch: 0.0, ..Default::default() };
        camera.frame(Vec3::splat(-1.0), Vec3::splat(1.0));
        let toward = (camera.eye() - camera.target).normalize();

        let depth = EyeDepth::render(&mesh, &camera, 256, 256);

        assert!(depth.visible(toward));
        assert!(!depth.visible(-toward));
        assert!(!depth.visible(Vec3::new(100.0, 0.0, 0.0)));

        // The far side is behind every surface around it: hidden for sure, no exact test needed
        assert!(!depth.uncertain(-toward));
        assert!(depth.uncertain(toward));
        assert!(!depth.uncertain(Vec3::new(100.0, 0.0, 0.0)), "outside the view");

        // Beside empty pixels (a silhouette) the buffer can't prove a point hidden
        assert!(depth.uncertain(Vec3::new(0.0, 1.0, 0.0)), "on the silhouette");
    }
}
