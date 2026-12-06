use super::histogram::StagedCounts;
use super::{PreparedPreview, PreviewFailure, PreviewResult, refused};
use crate::readback::Readback;

/// What a composited preview copies back from the device. An asynchronous compositor submits
/// the copies and collects them on a later try, so a preview never waits on the GPU.
pub(super) enum PreviewCopies {
    Histogram {
        counts: StagedCounts,
        color: bool,
    },
    /// The display size and one copy per requested map
    Maps {
        size: (u32, u32),
        reads: Vec<Readback>,
    },
    Thumbnail {
        extent: Option<(u32, u32)>,
        read: Readback,
    },
}

impl PreviewCopies {
    /// Encode and submit copies of `textures`, then start mapping them
    pub(super) fn copy(device: &wgpu::Device, queue: &wgpu::Queue, textures: &[&wgpu::Texture]) -> Result<Vec<Readback>, PreviewFailure> {
        crate::gpu_trace::scoped(device, "preview readback", || {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_preview_read") });
            let reads: Option<Vec<_>> = textures.iter().map(|texture| Readback::new_level(device, &mut encoder, texture, 0)).collect();
            queue.submit([encoder.finish()]);
            reads.inspect(|reads| reads.iter().for_each(Readback::map))
        })
        .map_err(PreviewFailure::Device)?
        .ok_or_else(|| refused("the preview texture cannot be read back"))
    }

    /// The finished preview once every copy is mapped: None while one is on its way
    pub(super) fn take(&self, prepared: &PreparedPreview) -> Option<Result<PreviewResult, PreviewFailure>> {
        match self {
            PreviewCopies::Histogram { counts, color } => Some(counts.take(*color)?.map(PreviewResult::Histogram)),
            PreviewCopies::Maps { size, reads } => {
                // Wait for the whole selection before allocating or expanding earlier maps
                for read in reads {
                    if !read.mapping_state()? {
                        return Some(Err(map_error()));
                    }
                }

                let (width, height) = *size;
                let mut maps = Vec::with_capacity(reads.len());
                for read in reads {
                    // A map the material does not write is one neutral texel
                    let map = pixels(read)?.and_then(|(w, h, bytes)| match (w, h) {
                        (1, 1) => Ok(bytes.repeat((width * height) as usize)),
                        size if size == (width, height) => Ok(bytes),
                        _ => Err(refused("the GPU display map is not the display size")),
                    });
                    match map {
                        Ok(map) => maps.push(map),
                        Err(error) => return Some(Err(error)),
                    }
                }
                Some(Ok(PreviewResult::Maps(((width, height), maps))))
            }
            PreviewCopies::Thumbnail { extent, read } => Some(pixels(read)?.and_then(|(width, height, mut rgba)| {
                if Some((width, height)) != *extent {
                    return Err(refused("the GPU thumbnail is not the display size"));
                }

                // The mask view leaves uncovered texels opaque black; thumbnails show them transparent
                if matches!(prepared.output, super::Output::Thumbnail { mask: true }) {
                    let gbuf = &prepared.gbuf;
                    let step = gbuf.width.checked_div(width).unwrap_or(1).max(1);
                    for (offset, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let (x, y) = (offset as u32 % width, offset as u32 / width);
                        if !gbuf.covered((y * step * gbuf.width + x * step) as usize) {
                            *pixel = [0; 4];
                        }
                    }
                }
                Ok(PreviewResult::Thumbnail(width, height, rgba))
            })),
        }
    }

    /// Poll until every copy is mapped, without holding the device in a wait (a synchronous compositor)
    pub(super) fn wait(&self, device: &wgpu::Device, prepared: &PreparedPreview) -> Result<PreviewResult, PreviewFailure> {
        // Browser mapping callbacks need the event loop to continue
        if cfg!(target_arch = "wasm32") {
            return Err(PreviewFailure::Device(crate::gpu_memory::device_error("preview readback", "the map could not be read")));
        }

        loop {
            poll(device)?;
            if let Some(result) = self.take(prepared) {
                return result;
            }

            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// Run the device's callbacks without waiting on the GPU
pub(super) fn poll(device: &wgpu::Device) -> Result<(), PreviewFailure> {
    device.poll(wgpu::PollType::Poll).map(drop).map_err(|error| PreviewFailure::Device(crate::gpu_memory::device_error("preview readback", &error.to_string())))
}

/// A mapped copy's width, height and bytes
type Pixels = (u32, u32, Vec<u8>);

fn pixels(read: &Readback) -> Option<Result<Pixels, PreviewFailure>> {
    Some(read.take()?.ok_or_else(map_error))
}

fn map_error() -> PreviewFailure {
    PreviewFailure::Device(crate::gpu_memory::device_error("preview readback", "the map could not be read"))
}
