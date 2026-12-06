use super::TileStroke;

/// Full coverage on the tile under each texture-space dab, or a GPU error for every append
pub(super) struct TileBrush {
    pub(super) fail: bool,
}

impl crate::brush_device::BrushDevice for TileBrush {
    fn start(&self, surface: crate::brush_device::BrushSurface) -> Result<Box<dyn crate::brush_device::DeviceStroke>, crate::gpu_failure::GpuFailure> {
        Ok(Box::new(TileStroke { size: (surface.uv.width, surface.uv.height), fail: self.fail }))
    }
}
