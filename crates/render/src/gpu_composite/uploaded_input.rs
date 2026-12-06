use super::{IdBakeCache, TileImageAtlas};
use crate::gpu_image_source::GpuProjectorDepth;

pub(super) enum UploadedInput {
    IdBake(usize, IdBakeCache),
    Atlas(usize, Box<TileImageAtlas>, Option<GpuProjectorDepth>),
}
