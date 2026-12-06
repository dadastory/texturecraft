use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use texturecraft_engine::brush_device::{BrushDevice, BrushSurface, DeviceStroke};
use texturecraft_engine::gpu_failure::GpuFailure;

pub(super) struct BrushStartCounter(pub(super) Arc<AtomicUsize>);

impl BrushDevice for BrushStartCounter {
    fn start(&self, _: BrushSurface) -> Result<Box<dyn DeviceStroke>, GpuFailure> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Err(GpuFailure::Refused("test brush does not rasterize".into()))
    }
}
