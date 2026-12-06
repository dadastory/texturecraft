use super::{CarriedSlot, Channel, CloneSource, LiveCarried, SourceMaps, source_layout, upload_source};

pub(in super::super) struct GpuClone {
    /// The carried channels with their layer in the scalar or the color maps
    pub(super) channels: Vec<(Channel, bool, u32)>,
    pub(super) source: SourceMaps,
}

impl GpuClone {
    /// The clone's source from `maps` (composited on the GPU) or uploaded from `clone`'s values
    pub(in super::super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        clone: &CloneSource,
        maps: Option<SourceMaps>,
    ) -> Result<GpuClone, String> {
        let channels = source_layout(device, size, &clone.channels)?;
        let source = match maps {
            Some(maps) => maps,
            None if clone.composited.is_some() => return Err("The clone's composited source is missing.".into()),
            None => upload_source(device, queue, size, &clone.channels, &channels)?,
        };
        Ok(GpuClone { channels, source })
    }

    /// The source maps for the live compositor, read at the clone `offset`: scalar channels four
    /// per RGBA16 layer, color channels one layer each
    pub(in super::super) fn live(&self, offset: [i32; 2]) -> LiveCarried {
        let channels = self
            .channels
            .iter()
            .map(|&(channel, color, layer)| {
                let slot = if color {
                    CarriedSlot { color, layer, component: 0, alpha: None }
                } else {
                    CarriedSlot { color, layer: layer / 4, component: layer % 4, alpha: None }
                };
                (channel, slot)
            })
            .collect();
        LiveCarried::new(&self.source.0, &self.source.1, offset, channels)
    }

    /// The source layers (scalar groups of four, then colors)
    pub(super) fn layers(&self) -> Vec<(&wgpu::Texture, u32)> {
        let scalars = self.channels.iter().filter(|(_, color, _)| !*color).count() as u32;
        let colors = self.channels.len() as u32 - scalars;
        (0..scalars.div_ceil(4)).map(|layer| (&self.source.0, layer)).chain((0..colors).map(|layer| (&self.source.1, layer))).collect()
    }
}
