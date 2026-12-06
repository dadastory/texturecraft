use super::{DepthDevice, EyeDepth, Mesh, OrbitCamera};

/// Reports a GPU error for every raster
pub(super) struct FailingDevice;

impl DepthDevice for FailingDevice {
    fn eye_depth(&self, _: &Mesh, _: &OrbitCamera, _: (u32, u32), _: bool, _: &dyn Fn(usize) -> bool) -> Result<EyeDepth, String> {
        Err("The GPU reported an error in a test".into())
    }
}
