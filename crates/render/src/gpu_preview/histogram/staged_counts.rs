use std::sync::{Arc, Mutex, PoisonError};

use super::{HISTOGRAM_BINS, PreviewFailure};
use texturecraft_compose::EffectHistogram;

/// A histogram's counters on their way back from the device
pub(in super::super) struct StagedCounts {
    pub(super) staging: wgpu::Buffer,
    /// Set by the map callback: whether mapping worked
    pub(super) mapped: Arc<Mutex<Option<bool>>>,
}

impl StagedCounts {
    /// The histogram once the counters are mapped: None while they are on their way
    pub(in super::super) fn take(&self, color: bool) -> Option<Result<EffectHistogram, PreviewFailure>> {
        let mapped = (*self.mapped.lock().unwrap_or_else(PoisonError::into_inner))?;
        let failed = |error: String| PreviewFailure::Device(crate::gpu_memory::device_error("histogram readback", &error));
        if !mapped {
            return Some(Err(failed("the map could not be read".into())));
        }

        Some(self.counts(color).map_err(failed))
    }

    pub(super) fn counts(&self, color: bool) -> Result<EffectHistogram, String> {
        let data = self.staging.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        let values: &[u32] = bytemuck::try_cast_slice(&data).map_err(|e| e.to_string())?;
        let mut histogram = EffectHistogram::new(HISTOGRAM_BINS, color);
        if color {
            for (dst, src) in histogram.components.iter_mut().zip(values.as_chunks::<HISTOGRAM_BINS>().0.iter()) {
                dst.copy_from_slice(src);
            }
            for (i, total) in histogram.all.iter_mut().enumerate() {
                *total = histogram.components.iter().map(|c| c[i]).sum();
            }
            histogram.luminance.copy_from_slice(&values[3 * HISTOGRAM_BINS..]);
        } else {
            histogram.all.copy_from_slice(values);
            histogram.luminance.copy_from_slice(values);
        }
        Ok(histogram)
    }
}
