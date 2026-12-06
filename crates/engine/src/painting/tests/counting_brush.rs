use super::CountingStroke;

#[derive(Default)]
pub(super) struct CountingBrush {
    pub(super) appends: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub(super) reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub(super) release_ink: bool,
}

impl crate::brush_device::BrushDevice for CountingBrush {
    fn start(&self, _: crate::brush_device::BrushSurface) -> Result<Box<dyn crate::brush_device::DeviceStroke>, crate::gpu_failure::GpuFailure> {
        Ok(Box::new(CountingStroke { appends: self.appends.clone(), reads: self.reads.clone(), release_ink: self.release_ink }))
    }
}
