use super::Arc;

/// One exact-f32 plane of the atlas (P1: a projector depth grid), row by row: `texels`, or what
/// `raster` writes on the GPU. The atlas keeps a weak pointer to `texels` (empty for a GPU
/// raster), so a plane rebuilt for every program rebuilds the atlas.
#[derive(Clone, Debug)]
pub(crate) struct RawPlane {
    pub(crate) size: [u32; 2],
    pub(crate) texels: Arc<Vec<f32>>,
    pub(crate) raster: Option<Arc<crate::gpu_image_source::DepthGrid>>,
}
