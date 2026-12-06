use super::{Arc, DisplayKind, HeadlessPreviews, Mutex};

use texturecraft_engine::composite_device::{CompositeDevice, CompositeJob, DisplayMaps};
use texturecraft_engine::gpu_failure::GpuFailure;

/// The test GPU's previews behind a gate: a composite starts only once the test opens it.
/// It logs when the worker reaches the device and how the renderer answered.
pub(super) struct GatedPreviewDevice(pub(super) HeadlessPreviews, pub(super) Mutex<std::sync::mpsc::Receiver<()>>, pub(super) Arc<Mutex<Vec<String>>>);

impl CompositeDevice for GatedPreviewDevice {
    fn display_maps(&self, job: &CompositeJob, kinds: &[DisplayKind]) -> Result<DisplayMaps, GpuFailure> {
        self.2.lock().unwrap().push("reached the device".into());
        let _ = self.1.lock().unwrap().recv();
        let maps = self.0.display_maps(job, kinds);
        self.2.lock().unwrap().push(match &maps {
            Ok(_) => "composited".into(),
            Err(GpuFailure::Device(error)) if error.contains("cancelled") => "cancelled".into(),
            Err(error) => format!("failed: {error}"),
        });
        maps
    }

    fn thumbnail(&self, job: &CompositeJob, output: texturecraft_engine::compose::ThumbOutput) -> Result<texturecraft_engine::compose::ThumbImage, GpuFailure> {
        self.0.thumbnail(job, output)
    }
}
