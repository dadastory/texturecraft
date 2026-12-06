use super::{AtomicUsize, CompositeDevice, CompositeJob, DisplayKind, DisplayMaps, GpuFailure, Ordering, ThumbImage, ThumbOutput};

/// Answers every composite with `failure`, or with mid-gray base color, metallic 1,
/// roughness 0 and height 0.25 everywhere; counts its composites
pub(super) struct FakeDevice {
    pub(super) failure: Option<GpuFailure>,
    pub(super) composites: AtomicUsize,
    /// Halvings past the job's shift (a device whose textures cannot hold the set)
    pub(super) reduced: u32,
    pub(super) cancel_on_failure: bool,
}

impl CompositeDevice for FakeDevice {
    fn display_maps(&self, job: &CompositeJob, kinds: &[DisplayKind]) -> Result<DisplayMaps, GpuFailure> {
        self.composites.fetch_add(1, Ordering::Relaxed);
        if let Some(failure) = &self.failure {
            if self.cancel_on_failure {
                job.cancel.unwrap().store(true, Ordering::Release);
            }

            return Err(failure.clone());
        }

        let size = (job.gbuf.width >> (job.shift + self.reduced), job.gbuf.height >> (job.shift + self.reduced));
        let texels = (size.0 * size.1) as usize;
        let height = half::f16::from_f32(0.25).to_le_bytes();
        let maps = kinds
            .iter()
            .map(|kind| match kind {
                DisplayKind::Orm => [255, 0, 255, 128].repeat(texels),
                DisplayKind::Height => [height[0], height[1], 0, 0, 0, 0, 0, 0].repeat(texels),
                _ => [188, 188, 188, 255].repeat(texels),
            })
            .collect();
        Ok((size, maps))
    }

    fn thumbnail(&self, job: &CompositeJob, _output: ThumbOutput) -> Result<ThumbImage, GpuFailure> {
        self.composites.fetch_add(1, Ordering::Relaxed);
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }

        let (width, height) = (job.gbuf.width >> job.shift, job.gbuf.height >> job.shift);
        Ok(ThumbImage { width, height, rgba: [1, 2, 3, 4].repeat((width * height) as usize) })
    }
}
