use super::{DeviceStroke, Headless, Mutex, brush_device};

pub(super) struct HeadlessBrush(pub(super) Mutex<Headless>);

impl brush_device::BrushDevice for HeadlessBrush {
    fn start(&self, surface: brush_device::BrushSurface) -> Result<Box<dyn brush_device::DeviceStroke>, texturecraft_engine::gpu_failure::GpuFailure> {
        self.start_for_view(surface, false)
    }

    fn start_for_view(
        &self,
        surface: brush_device::BrushSurface,
        uv_only: bool,
    ) -> Result<Box<dyn brush_device::DeviceStroke>, texturecraft_engine::gpu_failure::GpuFailure> {
        let Headless { renderer, device, queue, .. } = &mut *self.0.lock().unwrap();
        DeviceStroke::start(renderer, device, queue, surface, uv_only, None)
    }
}
