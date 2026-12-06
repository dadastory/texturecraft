use texturecraft_engine::compose::FlattenFolderError;
use texturecraft_engine::compose::eval::{FlatTile, FlattenedFolder};
use texturecraft_engine::core::LayerId;
use texturecraft_engine::flatten_device::{DeviceError, FlattenDevice, FlattenRequest};
use texturecraft_render::gpu_flatten::{self, FlattenInputs};

use super::{GpuState, egui_wgpu};

/// Flattens on the viewport's device with its compositor
pub(super) struct ViewportFlattenDevice(pub(super) egui_wgpu::RenderState);

impl ViewportFlattenDevice {
    fn run<R>(
        &self,
        request: &FlattenRequest<'_>,
        flatten: impl FnOnce(&mut texturecraft_render::Renderer, &FlattenInputs<'_>) -> Result<R, String>,
    ) -> Result<R, DeviceError> {
        if !gpu_flatten::available(&self.0.device) {
            return Err(DeviceError::Unavailable("the viewport's adapter cannot composite on the GPU".into()));
        }

        let mut renderer = self.0.renderer.write();
        let gpu = renderer.callback_resources.get_mut::<GpuState>().ok_or_else(|| DeviceError::Unavailable("the GPU renderer is not set up".into()))?;
        let inputs = FlattenInputs {
            project: request.project,
            pixels: request.pixels,
            images: request.images,
            mesh: request.mesh,
            gbuf: request.gbuf,
            baked: request.baked,
            ts: request.ts,
            tiles: request.tiles,
        };
        flatten(&mut gpu.renderer, &inputs).map_err(DeviceError::Failed)
    }
}

impl FlattenDevice for ViewportFlattenDevice {
    fn flatten_layer(&self, request: &FlattenRequest<'_>, layer: LayerId) -> Result<Vec<FlatTile>, DeviceError> {
        self.run(request, |renderer, inputs| gpu_flatten::flatten_layer((&self.0.device, &self.0.queue), renderer, inputs, layer))
    }

    fn flatten_folder(&self, request: &FlattenRequest<'_>, folder: LayerId) -> Result<Result<FlattenedFolder, FlattenFolderError>, DeviceError> {
        self.run(request, |renderer, inputs| gpu_flatten::flatten_folder((&self.0.device, &self.0.queue), renderer, inputs, folder))
    }
}
