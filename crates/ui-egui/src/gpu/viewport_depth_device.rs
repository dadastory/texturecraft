use std::sync::OnceLock;

use texturecraft_engine::depth_device::DepthDevice;
use texturecraft_engine::geom::{Mesh, OrbitCamera};
use texturecraft_engine::paint::EyeDepth;
use texturecraft_render::gpu_eye_depth::GpuEyeDepth;

use super::{GpuState, egui_wgpu};

/// The viewport's device rasterizing the paint camera's depth, its passes compiled on first use
pub(super) struct ViewportDepthDevice {
    pub(super) render_state: egui_wgpu::RenderState,
    pub(super) passes: OnceLock<Result<GpuEyeDepth, String>>,
}

impl DepthDevice for ViewportDepthDevice {
    fn eye_depth(
        &self,
        mesh: &Mesh,
        camera: &OrbitCamera,
        size: (u32, u32),
        record_triangles: bool,
        include: &dyn Fn(usize) -> bool,
    ) -> Result<EyeDepth, String> {
        let (device, queue) = (&self.render_state.device, &self.render_state.queue);
        let passes = self.passes.get_or_init(|| GpuEyeDepth::new(device)).as_ref().map_err(Clone::clone)?;
        match passes.render((device, queue), mesh, camera, size, record_triangles, include) {
            // Out of GPU memory: free the compositor's cached inputs and try once more
            Err(error) if texturecraft_render::gpu_memory::is_out_of_memory(&error) => {
                if let Some(gpu) = self.render_state.renderer.write().callback_resources.get_mut::<GpuState>() {
                    gpu.renderer.release_all_composite_inputs();
                }
                passes.render((device, queue), mesh, camera, size, record_triangles, include)
            }
            result => result,
        }
    }
}
