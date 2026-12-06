use texturecraft_engine::compose::FlattenFolderError;
use texturecraft_engine::compose::eval::{FlatTile, FlattenedFolder};
use texturecraft_engine::core::{Channel, LayerId};
use texturecraft_engine::flatten_device::{DeviceError, FlattenDevice, FlattenRequest};
use texturecraft_engine::texel::TILE_AREA;

/// Lays down one roughness tile of its own, has no usable GPU, or fails; finds every folder out of range
pub(super) struct TestFlattenDevice {
    pub(super) error: Option<DeviceError>,
}

/// The roughness tile the device lays down: a ramp no flatten of the test's fill gives
pub(super) fn device_tile() -> Vec<u16> {
    (0..TILE_AREA * 2).map(|at| at as u16).collect()
}

impl FlattenDevice for TestFlattenDevice {
    fn flatten_layer(&self, _: &FlattenRequest<'_>, _: LayerId) -> Result<Vec<FlatTile>, DeviceError> {
        self.error.clone().map_or(Ok(vec![(Channel::Roughness, (0, 0), device_tile())]), Err)
    }

    fn flatten_folder(&self, _: &FlattenRequest<'_>, _: LayerId) -> Result<Result<FlattenedFolder, FlattenFolderError>, DeviceError> {
        Ok(Err(FlattenFolderError::ValueOutOfRange))
    }
}
