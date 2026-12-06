/// What a registered image is read for. The GPU port packages register images only through
/// [`super::MaterialImages::register_image`]; P1 owns this type and adds kinds (mip-mapped, nearest, …)
/// as variants here, keeping that signature. P3 (Color Selection ID maps, effect image inputs)
/// and P7 (the mask image a stroke paints) read plain texels with `Material`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageUse {
    /// The image's texels alone (Bilinear Sharp and Nearest reads).
    Material,
    /// The image and its halved levels as stored: Bilinear HQ of a scalar, normal or alpha read.
    Mipmapped,
    /// The image and its halved levels for a colour read: an sRGB image's levels are linear.
    MipmappedColor,
    /// The image and either chain of its halved levels: an alpha read, whose levels agree in both.
    MipmappedAlpha,
}
