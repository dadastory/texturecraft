use super::{CompositeDevice, CompositeJob, GpuFailure, Ordering, ThumbImage, ThumbOutput};

/// Answers every thumbnail with `failure`, or with one color at the job's display size
pub(super) struct ThumbDevice(pub(super) Option<GpuFailure>);

impl CompositeDevice for ThumbDevice {
    fn display_maps(&self, _job: &CompositeJob, _kinds: &[texturecraft_compose::DisplayKind]) -> Result<crate::composite_device::DisplayMaps, GpuFailure> {
        Err(GpuFailure::Refused("thumbnails only".into()))
    }

    fn thumbnail(&self, job: &CompositeJob, _output: ThumbOutput) -> Result<ThumbImage, GpuFailure> {
        if job.cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
            return Err(GpuFailure::Device("the preview was cancelled".into()));
        }

        if let Some(failure) = &self.0 {
            return Err(failure.clone());
        }

        let (width, height) = (job.gbuf.width >> job.shift, job.gbuf.height >> job.shift);
        Ok(ThumbImage { width, height, rgba: [9, 8, 7, 6].repeat((width * height) as usize) })
    }
}
