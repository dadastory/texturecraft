//! CLI and MCP flattens run on a GPU device of their own, made at the first flatten.

use std::sync::{Arc, Mutex, PoisonError};

use texturecraft_engine::compose::FlattenFolderError;
use texturecraft_engine::compose::eval::{FlatTile, FlattenedFolder};
use texturecraft_engine::core::LayerId;
use texturecraft_engine::flatten_device::{DeviceError, FlattenDevice, FlattenRequest};
use texturecraft_render::gpu_flatten::{self, FlattenInputs};
use texturecraft_render::headless::Headless;

/// The GPU flatten device of a headless session; without a usable adapter every flatten stays on the CPU
#[derive(Default)]
pub struct HeadlessFlattener {
    gpu: Mutex<Option<Result<Headless, String>>>,
}

impl HeadlessFlattener {
    fn run<R>(&self, request: &FlattenRequest<'_>, flatten: impl FnOnce(&mut Headless, &FlattenInputs<'_>) -> Result<R, String>) -> Result<R, DeviceError> {
        let mut gpu = self.gpu.lock().unwrap_or_else(PoisonError::into_inner);
        let gpu = gpu.get_or_insert_with(device).as_mut().map_err(|error| DeviceError::Unavailable(error.clone()))?;
        if !gpu_flatten::available(&gpu.device) {
            return Err(DeviceError::Unavailable(format!("{} cannot composite on the GPU", gpu.adapter_name)));
        }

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
        flatten(gpu, &inputs).map_err(DeviceError::Failed)
    }
}

/// The flattener's device: an error the flatten's own scopes miss is logged, not raised
fn device() -> Result<Headless, String> {
    let gpu = Headless::for_compositing()?;
    gpu.device.on_uncaptured_error(Arc::new(|error: texturecraft_render::wgpu::Error| log::warn!("GPU flatten error: {error}")));
    Ok(gpu)
}

impl FlattenDevice for HeadlessFlattener {
    fn flatten_layer(&self, request: &FlattenRequest<'_>, layer: LayerId) -> Result<Vec<FlatTile>, DeviceError> {
        self.run(request, |gpu, inputs| gpu_flatten::flatten_layer((&gpu.device, &gpu.queue), &mut gpu.renderer, inputs, layer))
    }

    fn flatten_folder(&self, request: &FlattenRequest<'_>, folder: LayerId) -> Result<Result<FlattenedFolder, FlattenFolderError>, DeviceError> {
        self.run(request, |gpu, inputs| gpu_flatten::flatten_folder((&gpu.device, &gpu.queue), &mut gpu.renderer, inputs, folder))
    }
}

#[cfg(test)]
mod tests {
    use super::device;

    #[test]
    fn a_software_adapter_leaves_flattening_to_the_cpu() {
        if std::env::var_os("TC_CI_LAVAPIPE").is_none() {
            return;
        }

        let adapter = texturecraft_render::headless::adapter().expect("Lavapipe adapter").get_info();
        assert_eq!(adapter.device_type, texturecraft_render::wgpu::DeviceType::Cpu);

        let result = device();

        assert!(result.is_err_and(|reason| reason.contains("composites layers on the CPU")));
    }
}
