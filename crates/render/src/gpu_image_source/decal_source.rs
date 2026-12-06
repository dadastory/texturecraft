use super::Decal;

#[derive(Debug, PartialEq)]
pub(super) struct DecalSource {
    pub(super) frame: Decal,
    /// The images whose alpha crops the frame, the first one there at a texel
    pub(super) alpha_images: Vec<DecalAlpha>,
}

mod decal_alpha;
pub(crate) use decal_alpha::DecalAlpha;
