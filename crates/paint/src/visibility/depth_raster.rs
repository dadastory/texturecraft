use super::{BIAS_PER_RADIUS, EDGE_TOLERANCE, EyeDepth, Mat4, Mesh, OrbitCamera, RangeInclusive, Vec2, Vec3, Vec4, out_of_memory, screen_point};

/// What rasterizing a camera's depth starts from, shared by the software raster here and the
/// GPU's (`texturecraft_render::gpu_eye_depth`), which must give the same buffer.
pub struct DepthRaster {
    pub width: u32,
    pub height: u32,
    /// Each vertex on screen (pixels, origin top-left), None behind the camera
    pub screen: Vec<Option<Vec2>>,
    /// Each vertex's depth key, smaller nearer: view depth in an orthographic view, minus the
    /// inverse view depth in a perspective one (affine on screen, without the precision loss of
    /// normalized clip depth)
    pub vertex_depth: Vec<f32>,
    /// The depth keys between the camera's near and far planes
    pub depth_range: RangeInclusive<f32>,
    /// How far outside a triangle (in barycentric weight) a pixel centre still counts: none when
    /// recording triangles, where it could expose hidden faces at silhouettes
    pub edge_tolerance: f32,
    /// The projection's horizontal and vertical scale, for [`DepthRaster::distance`]
    pub scale: Vec2,
    pub ortho: bool,
    pub(super) view_proj: Mat4,
    pub(super) eye: Vec3,
    pub(super) orthographic_to_eye: Option<Vec3>,
    pub(super) bias: f32,
}

impl DepthRaster {
    /// Rasterizing `mesh` seen by `camera` into a `width × height` buffer, or the error when its
    /// per-vertex arrays do not fit in memory.
    pub fn new(mesh: &Mesh, camera: &OrbitCamera, width: u32, height: u32, record_triangles: bool) -> Result<Self, String> {
        let (width, height) = (width.max(1), height.max(1));
        let projection = camera.proj(width as f32 / height as f32);
        let view = camera.view();
        let view_proj = projection * view;
        let depth_key = |view_depth: f32| if camera.ortho { view_depth } else { -view_depth.recip() };
        let inverse_projection = projection.inverse();
        let clip_depth = |z: f32| {
            let point = inverse_projection * Vec4::new(0.0, 0.0, z, 1.0);
            depth_key(-point.z / point.w)
        };
        let size = Vec2::new(width as f32, height as f32);
        let mut screen = Vec::new();
        screen.try_reserve_exact(mesh.positions.len()).map_err(|_| out_of_memory(width, height))?;
        screen.extend(mesh.positions.iter().map(|position| screen_point(view_proj, *position, size)));
        let mut vertex_depth = Vec::new();
        vertex_depth.try_reserve_exact(mesh.positions.len()).map_err(|_| out_of_memory(width, height))?;
        vertex_depth.extend(mesh.positions.iter().map(|position| depth_key(-(view * position.extend(1.0)).z)));
        Ok(DepthRaster {
            width,
            height,
            screen,
            vertex_depth,
            depth_range: clip_depth(0.0)..=clip_depth(1.0),
            edge_tolerance: if record_triangles { 0.0 } else { EDGE_TOLERANCE },
            scale: Vec2::new(projection.x_axis.x, projection.y_axis.y),
            ortho: camera.ortho,
            view_proj,
            eye: camera.eye(),
            orthographic_to_eye: camera.ortho.then(|| -camera.forward()),
            bias: mesh.radius() * BIAS_PER_RADIUS,
        })
    }

    /// The eye distance of the surface whose depth key at pixel (`column`, `row`) is `depth`.
    pub fn distance(&self, column: usize, row: usize, depth: f32) -> f32 {
        let view_x = ((column as f32 + 0.5) / self.width as f32 * 2.0 - 1.0) / self.scale.x;
        let view_y = (1.0 - (row as f32 + 0.5) / self.height as f32 * 2.0) / self.scale.y;
        let radial_squared = view_x * view_x + view_y * view_y;
        if self.ortho { (radial_squared + depth * depth).sqrt() } else { (radial_squared + 1.0).sqrt() / -depth }
    }

    /// The buffer from its eye distances (f32::MAX where empty) and nearest triangles (empty
    /// unless recorded).
    pub fn finish(self, dist: Vec<f32>, triangle: Vec<u32>) -> EyeDepth {
        EyeDepth {
            width: self.width,
            height: self.height,
            view_proj: self.view_proj,
            eye: self.eye,
            orthographic_to_eye: self.orthographic_to_eye,
            dist,
            triangle,
            bias: self.bias,
        }
    }
}
