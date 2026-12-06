use super::Tex;

/// A filtered texture and matching diffuse coefficients ready to install together.
pub struct PreparedEnvironment {
    pub(super) texture: Tex,
    pub(super) irradiance: [[f32; 3]; 9],
    pub(super) name: String,
    pub(super) imported: bool,
    #[cfg(test)]
    pub(super) computed: bool,
}
