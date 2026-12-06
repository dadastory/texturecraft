use super::IdleStroke;

/// Starts every stroke and paints nothing
pub(super) struct IdleBrush;

impl crate::brush_device::BrushDevice for IdleBrush {
    fn start(&self, _: crate::brush_device::BrushSurface) -> Result<Box<dyn crate::brush_device::DeviceStroke>, crate::gpu_failure::GpuFailure> {
        Ok(Box::new(IdleStroke))
    }
}
