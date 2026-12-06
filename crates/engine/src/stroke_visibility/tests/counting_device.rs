use super::{AtomicUsize, DepthDevice, EyeDepth, Mesh, OrbitCamera, Ordering};

/// Counts its rasters and hands back the software raster
pub(super) struct CountingDevice(pub(super) AtomicUsize);

impl DepthDevice for CountingDevice {
    fn eye_depth(&self, mesh: &Mesh, camera: &OrbitCamera, size: (u32, u32), record: bool, include: &dyn Fn(usize) -> bool) -> Result<EyeDepth, String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(EyeDepth::rasterize(mesh, camera, size.0, size.1, record, include))
    }
}
