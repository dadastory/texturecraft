/// A GPU brush that does not start, with `failure`
pub(super) struct NotStarting(pub(super) texturecraft_engine::gpu_failure::GpuFailure);

impl texturecraft_engine::brush_device::BrushDevice for NotStarting {
    fn start(
        &self,
        _: texturecraft_engine::brush_device::BrushSurface,
    ) -> Result<Box<dyn texturecraft_engine::brush_device::DeviceStroke>, texturecraft_engine::gpu_failure::GpuFailure> {
        Err(self.0.clone())
    }
}
