/// Which halved levels of a colour image the atlas holds besides the image. P1 (fill sampling)
/// chooses per image through `MaterialImages::atlas_images`; `None` uploads exactly what the
/// atlas held before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AtlasMips {
    #[default]
    None,
    /// `ImageRes::mip_chain`: the levels as stored (Bilinear HQ of scalar and alpha reads).
    Stored,
    /// `ImageRes::linear_mip_chain`: RGB linear, alpha unchanged (an sRGB image's colour read).
    LinearColor,
}
