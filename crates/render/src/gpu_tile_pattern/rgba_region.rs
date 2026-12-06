use super::{ImageRegion, RgbaEncoding, RgbaLevel};

pub(super) struct RgbaRegion {
    pub(super) encoding: RgbaEncoding,
    pub(super) planes: Vec<ImageRegion>,
    /// The halved levels held besides the image, level 1 first: size, encoding and planes each
    pub(super) levels: Vec<RgbaLevel>,
}
