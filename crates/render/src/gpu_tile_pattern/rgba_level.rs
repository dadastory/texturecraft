use super::{ImageRegion, RgbaEncoding};

pub(super) struct RgbaLevel {
    pub(super) size: [u32; 2],
    pub(super) encoding: RgbaEncoding,
    pub(super) planes: Vec<ImageRegion>,
}
