use eframe::egui_wgpu::{CallbackResources, CallbackTrait};
use texturecraft_render::wgpu;

/// Let a deferred cache sample finish without a scene to draw.
pub(super) struct ClosedViewportCallback;

impl CallbackTrait for ClosedViewportCallback {
    fn finish_prepare(
        &self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get_mut::<crate::gpu::GpuState>() {
            gpu.report_cache_usage();
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, _pass: &mut wgpu::RenderPass<'static>, _resources: &CallbackResources) {}
}
