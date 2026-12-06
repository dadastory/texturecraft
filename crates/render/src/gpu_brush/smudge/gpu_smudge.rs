use super::{
    COLOR_TILE_WORDS, CarriedSlot, Channel, LANE_WORDS, Lane, LiveCarried, SCALAR_TILE_WORDS, SmudgePipelines, SmudgeSource, SmudgeUniform, SourceMaps,
    StampSource, alpha_index, array_texture, buffer, check_limits, source_layout, upload_source_with,
};

pub(in super::super) struct GpuSmudge {
    pub(super) pipelines: SmudgePipelines,
    pub(super) uniform: wgpu::Buffer,
    /// The carried channels with their layer in the scalar or the color textures
    pub(super) channels: Vec<(Channel, bool, u32)>,
    /// Every channel keeps its own alpha: R16 layers after the scalar values in the carried and
    /// the lanes' scalar maps (scalars first, then colors, see [`alpha_index`])
    pub(super) channel_alphas: bool,
    pub(super) isolated: bool,
    pub(super) tile_words: u32,
    pub(super) source: (wgpu::Texture, wgpu::Texture),
    pub(super) carried: (wgpu::Texture, wgpu::Texture),
    /// Lane by symmetry copy (isolated) or the stroke's one lane, and the lanes' state
    pub(super) sources: Vec<Option<StampSource>>,
    pub(super) lanes: Vec<Lane>,
    pub(super) lane_state: wgpu::Buffer,
    /// Bound in place of lane textures when the copies share the stroke's
    pub(super) blank: Lane,
    /// One deposit output per chunk position, reused by every stamp (a stamp's chunks need their
    /// own, as all of them deposit before any copies back)
    pub(super) outputs: Vec<wgpu::Buffer>,
    /// Tests: fewer tiles per chunk than the device's limits allow
    #[cfg(test)]
    pub(super) chunk_limit: Option<usize>,
    /// Tests: how many deposit outputs the stroke allocated
    #[cfg(test)]
    pub(super) output_allocations: usize,
}

impl GpuSmudge {
    /// Allocate the stroke's carried values (zero) for `source`, taking its values from `maps`
    /// (composited on the GPU, [`source_layout`]) or uploading them from `source`.
    pub(in super::super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: SmudgePipelines,
        size: [u32; 2],
        source: &SmudgeSource,
        maps: Option<SourceMaps>,
    ) -> Result<GpuSmudge, String> {
        check_limits(device)?;
        let channels = source_layout(device, size, &source.channels)?;
        let scalars = channels.iter().filter(|(_, color, _)| !*color).count() as u32;
        let colors = channels.len() as u32 - scalars;
        let coverage = source.coverage.as_deref().filter(|coverage| coverage.len() == channels.len());
        if source.coverage.is_some() && coverage.is_none() {
            return Err("The smudge source's coverage does not match its channels.".into());
        }

        let channel_alphas = if coverage.is_some() { channels.len() as u32 } else { 0 };
        if scalars + channel_alphas > device.limits().max_texture_array_layers {
            return Err("The carried channels exceed the adapter's texture array layers.".into());
        }

        let source_maps = match maps {
            Some(_) if coverage.is_some() => return Err("A composited smudge source has no per-channel coverage.".into()),
            Some(maps) => maps,
            None => upload_source_with(device, queue, size, &source.channels, &channels, coverage)?,
        };
        let lanes_per_tile = 1 + u32::from(source.isolated);
        let tile_words = lanes_per_tile * (SCALAR_TILE_WORDS * (1 + scalars + channel_alphas) + COLOR_TILE_WORDS * colors);
        let clone_offset = source.clone_offset.map_or([0; 2], |offset| super::super::brush_pipeline::clone_offset(offset, size));
        let uniform = SmudgeUniform {
            strength: source.strength,
            isolated: u32::from(source.isolated),
            scalars,
            colors,
            tile_words,
            channel_alphas: u32::from(coverage.is_some()),
            clone_mode: u32::from(source.clone_offset.is_some()),
            clone_offset,
            padding: [0; 3],
        };
        let params = buffer(device, "tc_smudge", size_of::<SmudgeUniform>() as u64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        queue.write_buffer(&params, 0, bytemuck::bytes_of(&uniform));
        Ok(GpuSmudge {
            pipelines,
            uniform: params,
            channels,
            channel_alphas: coverage.is_some(),
            isolated: source.isolated,
            tile_words,
            source: source_maps,
            carried: (
                array_texture(device, size, scalars + channel_alphas, wgpu::TextureFormat::R16Uint),
                array_texture(device, size, colors, wgpu::TextureFormat::Rgba16Uint),
            ),
            sources: Vec::new(),
            lanes: Vec::new(),
            lane_state: buffer(
                device,
                "tc_smudge_lanes",
                LANE_WORDS * 4 * 8,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            ),
            blank: Lane {
                alpha: super::super::texture(device, [1, 1], wgpu::TextureFormat::R16Uint),
                scalars: array_texture(device, [1, 1], 1, wgpu::TextureFormat::R16Uint),
                colors: array_texture(device, [1, 1], 1, wgpu::TextureFormat::Rgba16Uint),
            },
            outputs: Vec::new(),
            #[cfg(test)]
            chunk_limit: None,
            #[cfg(test)]
            output_allocations: 0,
        })
    }

    /// The lane of the copy `source` (the stroke's only lane unless isolated), its textures
    /// allocated and its state slot zeroed when the copy first stamps
    pub(super) fn lane(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, size: [u32; 2], source: Option<StampSource>) -> u32 {
        let source = source.filter(|_| self.isolated);
        if let Some(index) = self.sources.iter().position(|known| *known == source) {
            return index as u32;
        }

        let index = self.sources.len();
        self.sources.push(source);
        let needed = (index as u64 + 1) * LANE_WORDS * 4;
        if needed > self.lane_state.size() {
            let grown =
                buffer(device, "tc_smudge_lanes", needed * 2, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
            encoder.copy_buffer_to_buffer(&self.lane_state, 0, &grown, 0, Some(self.lane_state.size()));
            self.lane_state = grown;
        }
        encoder.clear_buffer(&self.lane_state, index as u64 * LANE_WORDS * 4, Some(LANE_WORDS * 4));
        if self.isolated {
            let (scalars, colors) = self.layers();
            self.lanes.push(Lane {
                alpha: super::super::texture(device, size, wgpu::TextureFormat::R16Uint),
                scalars: array_texture(device, size, scalars + self.alpha_layers(), wgpu::TextureFormat::R16Uint),
                colors: array_texture(device, size, colors, wgpu::TextureFormat::Rgba16Uint),
            });
        }
        index as u32
    }

    /// The carried values for the live compositor: one R16 layer per scalar channel, one RGBA16
    /// layer per color channel, read in place
    pub(in super::super) fn live(&self) -> LiveCarried {
        let channels = self
            .channels
            .iter()
            .map(|&(channel, color, layer)| (channel, CarriedSlot { color, layer, component: 0, alpha: self.alpha_layer(color, layer) }))
            .collect();
        LiveCarried::new(&self.carried.0, &self.carried.1, [0; 2], channels)
    }

    /// Every chunk of a stamp of `tiles` tiles deposits before any copies back, so all reads see
    /// the state before the stamp: each chunk position needs its own output, for its own chunk's
    /// tiles (the last chunk may be partial)
    pub(super) fn reserve_outputs(&mut self, device: &wgpu::Device, tiles: usize, per_chunk: usize, binding: u64) {
        for position in 0..tiles.div_ceil(per_chunk) {
            let position_tiles = (tiles - position * per_chunk).min(per_chunk) as u64;
            let output_bytes = position_tiles * u64::from(self.tile_words) * 4;
            if self.outputs.get(position).is_none_or(|output| output.size() < output_bytes) {
                let bytes = output_bytes.next_power_of_two().min(binding).max(output_bytes);
                let output = buffer(device, "tc_smudge_output", bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
                #[cfg(test)]
                {
                    self.output_allocations += 1;
                }
                match self.outputs.get_mut(position) {
                    Some(slot) => *slot = output,
                    None => self.outputs.push(output),
                }
            }
        }
    }

    pub(super) fn layers(&self) -> (u32, u32) {
        let colors = self.channels.iter().filter(|(_, color, _)| *color).count() as u32;
        (self.channels.len() as u32 - colors, colors)
    }

    /// The R16 layers of per-channel alphas after the scalar values (none without them)
    pub(super) fn alpha_layers(&self) -> u32 {
        if self.channel_alphas { self.channels.len() as u32 } else { 0 }
    }

    /// The scalar-map layer of a channel's own alpha
    pub(super) fn alpha_layer(&self, color: bool, layer: u32) -> Option<u32> {
        let scalars = self.layers().0;
        self.channel_alphas.then(|| scalars + alpha_index(scalars, color, layer))
    }
}
