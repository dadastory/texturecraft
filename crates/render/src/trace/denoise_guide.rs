use texturecraft_geom::glam::Vec3;

/// First-hit features that stay fixed across the denoiser's five passes.
pub(super) struct DenoiseGuide {
    pub(super) albedo: Vec3,
    pub(super) normal: Vec3,
    pub(super) depth: f32,
    pub(super) hit: bool,
}
