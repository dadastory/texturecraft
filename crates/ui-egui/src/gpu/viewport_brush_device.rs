use super::{DeviceStroke, GpuState, brush_device, egui_wgpu};
use texturecraft_engine::gpu_failure::GpuFailure;

pub(super) struct ViewportBrushDevice(pub(super) egui_wgpu::RenderState);

impl brush_device::BrushDevice for ViewportBrushDevice {
    fn start(&self, surface: brush_device::BrushSurface) -> Result<Box<dyn brush_device::DeviceStroke>, GpuFailure> {
        self.start_for_view(surface, false)
    }

    fn start_for_view(&self, surface: brush_device::BrushSurface, uv_only: bool) -> Result<Box<dyn brush_device::DeviceStroke>, GpuFailure> {
        let render_state = self.0.clone();
        let release = std::sync::Arc::new(move || {
            if let Some(gpu) = render_state.renderer.write().callback_resources.get_mut::<GpuState>() {
                gpu.renderer.release_all_composite_inputs();
            }
        });
        let mut renderer = self.0.renderer.write();
        let gpu = renderer.callback_resources.get_mut::<GpuState>().ok_or_else(|| GpuFailure::Refused("GPU renderer unavailable".into()))?;
        DeviceStroke::start(&mut gpu.renderer, &self.0.device, &self.0.queue, surface, uv_only, Some(release))
    }
}
