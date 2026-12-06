use super::{HeadlessBrush, brush_device};

/// Counts the strokes the GPU brush started
pub(super) struct CountingGpuBrush(pub(super) HeadlessBrush, pub(super) std::sync::atomic::AtomicUsize);

impl brush_device::BrushDevice for CountingGpuBrush {
    fn start(&self, surface: brush_device::BrushSurface) -> Result<Box<dyn brush_device::DeviceStroke>, texturecraft_engine::gpu_failure::GpuFailure> {
        let stroke = self.0.start(surface)?;
        self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(stroke)
    }
}
