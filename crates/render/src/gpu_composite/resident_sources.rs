use super::CompositeRegion;
use super::gpu_compositor::upload_composite_buffer;
use super::source_texels::SourceTexels;

/// Bytes per source on the device: its entry (texel and slot)
pub(super) const ENTRY_BYTES: u64 = 2 * size_of::<u32>() as u64;

/// Bytes per pair on the device for its source's slot
pub(super) const SLOT_BYTES: u64 = size_of::<u32>() as u64;

/// The sources of a reduced display's pairs on the device: each pair's slot, and each source's
/// texel with its slot, so the full-resolution composite of the sources' tiles can be gathered
pub(super) struct ResidentSources {
    pub(super) texels: SourceTexels,
    /// Each pair's source slot
    pub(super) slots: wgpu::Buffer,
    /// (source texel, slot) of every source, ascending
    pub(super) entries: wgpu::Buffer,
    /// The rectangles holding every source
    pub(super) regions: Vec<CompositeRegion>,
}

impl ResidentSources {
    /// The sources of `shown` pairs (`SeamCrossings::shown`) of a `width` texel wide set
    pub(super) fn new(device: &wgpu::Device, shown: &[[u32; 2]], width: u32) -> Result<Self, String> {
        let texels = SourceTexels::new(shown);
        let slots = upload_composite_buffer(device, "tc_seam_crossing_slots", bytemuck::cast_slice(&texels.pair_slots), wgpu::BufferUsages::STORAGE)?;
        let entries = Self::entries_buffer(device, texels.texels.iter().copied().zip(0..))?;
        let regions = SourceTexels::regions(texels.texels.iter().copied(), width);
        Ok(Self { texels, slots, entries, regions })
    }

    /// Bytes its buffers hold on the device
    pub(super) fn bytes(&self) -> u64 {
        self.slots.size() + self.entries.size()
    }

    /// The (texel, slot) entries of `slots` as a buffer, with their texels
    pub(super) fn entries_of(&self, device: &wgpu::Device, slots: &[u32]) -> Result<(wgpu::Buffer, Vec<u32>), String> {
        let texels: Vec<u32> = slots.iter().filter_map(|&slot| self.texels.texels.get(slot as usize).copied()).collect();
        let entries = Self::entries_buffer(device, texels.iter().copied().zip(slots.iter().copied()))?;
        Ok((entries, texels))
    }

    fn entries_buffer(device: &wgpu::Device, entries: impl Iterator<Item = (u32, u32)>) -> Result<wgpu::Buffer, String> {
        let words: Vec<[u32; 2]> = entries.map(|(texel, slot)| [texel, slot]).collect();
        upload_composite_buffer(device, "tc_seam_crossing_entries", bytemuck::cast_slice(&words), wgpu::BufferUsages::STORAGE)
    }
}
