use super::*;

/// One project to composite on both sides.
pub(crate) struct OracleCase<'a> {
    pub(crate) project: &'a Project,
    pub(crate) ts: usize,
    pub(crate) pixels: &'a PixelStore,
    pub(crate) baked: &'a BakedMaps,
    pub(crate) images: &'a ImageStore,
    pub(crate) mesh: &'a Arc<Mesh>,
    /// Also compare this layer's mask preview with `mask_image_sized` at the mask view's extent.
    pub(crate) mask_owner: Option<LayerId>,
    /// Also recomposite only this region and require the full result (a filter's halo).
    pub(crate) region: Option<CompositeRegion>,
    /// Pad the display as the viewport does: from island edges up to the radius, and across UV
    /// seams where the map lists texels past one
    pub(crate) padding: Option<(&'a PaddingMaps, u32)>,
    /// Halve the display this many times (`Renderer::set_display_shift`), as a reduced viewport texture size does
    pub(crate) shift: u32,
}

impl<'a> OracleCase<'a> {
    /// The material of texture set 0 at full display size with no bakes, images, mask comparison, region or padding.
    pub(crate) fn new(project: &'a Project, pixels: &'a PixelStore, baked: &'a BakedMaps, images: &'a ImageStore, mesh: &'a Arc<Mesh>) -> Self {
        Self { project, ts: 0, pixels, baked, images, mesh, mask_owner: None, region: None, padding: None, shift: 0 }
    }
}
