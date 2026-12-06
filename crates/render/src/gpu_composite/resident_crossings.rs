use std::collections::HashMap;
use std::sync::{Arc, Weak};

use texturecraft_texel::TILE;

use super::CompositeRegion;
use super::gpu_compositor::upload_composite_buffer;
use super::resident_sources::{ENTRY_BYTES, ResidentSources, SLOT_BYTES};
use super::selected_pairs::SelectedPairs;

/// Bytes of one gathered value: four f32
pub(super) const VALUE_BYTES: u64 = 16;

/// Bytes one pair holds on the device: its two texel indices, its place in the index buffer of a
/// whole update and its gathered value
pub(super) const PAIR_BYTES: u64 = 2 * size_of::<u32>() as u64 + size_of::<u32>() as u64 + VALUE_BYTES;

/// A padding map's list of texels past seams (`PaddingMaps::crossed`)
pub(super) type CrossedList = Vec<(u32, u32)>;

/// The pairs a display halved `shift` times shows (`SeamCrossings::shown`), uploaded once with
/// room for their gathered values, and indexed by the set tiles holding their padding texel or
/// source, so an update selects the pairs of its tiles instead of scanning every pair
pub(super) struct ResidentCrossings {
    list: Weak<CrossedList>,
    shift: u32,
    /// (padding texel in the display, source texel in the set) indices, the vertices the copy draws
    pub(super) pairs: wgpu::Buffer,
    /// One gathered source value per pair
    pub(super) values: wgpu::Buffer,
    /// Every pair's index, for a whole update
    all: wgpu::Buffer,
    count: u32,
    /// Each pair's padding texel in the display, for the mip chain
    targets: Vec<u32>,
    /// Display texels across
    width: u32,
    /// The pairs whose padding texel or source lies in each set tile
    by_tile: HashMap<(u32, u32), Vec<u32>>,
    /// The display texels the whole list writes
    bounds: CompositeRegion,
    /// A reduced display's sources at full resolution; none at full size
    pub(super) sources: Option<ResidentSources>,
}

impl ResidentCrossings {
    /// `size`: the set's texels across and down; `largest`: the device's largest storage binding
    pub(super) fn new(
        device: &wgpu::Device,
        (list, shift): (&Arc<CrossedList>, u32),
        shown: Vec<[u32; 2]>,
        (size, largest): ((u32, u32), u64),
    ) -> Result<Self, String> {
        let count = u32::try_from(shown.len()).map_err(|_| "Too many texels pad across UV seams for the GPU.")?;
        if u64::from(count) * VALUE_BYTES > largest {
            return Err("Padding across UV seams exceeds the adapter's storage-buffer limit.".into());
        }

        // The display's width, and the set's for the sources, which are set texels
        let width = (size.0 >> shift).max(1);
        let set_width = size.0.max(1);
        let tile_of = |texel: u32| (((texel % width) << shift) / TILE, ((texel / width) << shift) / TILE);
        let source_tile_of = |texel: u32| ((texel % set_width) / TILE, (texel / set_width) / TILE);
        let mut by_tile: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        let (mut min, mut max) = ([u32::MAX; 2], [0; 2]);
        for (index, &[texel, source]) in (0u32..).zip(&shown) {
            let (target_tile, source_tile) = (tile_of(texel), source_tile_of(source));
            by_tile.entry(target_tile).or_default().push(index);
            if source_tile != target_tile {
                by_tile.entry(source_tile).or_default().push(index);
            }
            let at = [texel % width, texel / width];
            min = [min[0].min(at[0]), min[1].min(at[1])];
            max = [max[0].max(at[0] + 1), max[1].max(at[1] + 1)];
        }

        let storage = wgpu::BufferUsages::STORAGE;
        let pairs = upload_composite_buffer(device, "tc_seam_crossing_pairs", bytemuck::cast_slice(&shown), storage | wgpu::BufferUsages::VERTEX)?;
        let all: Vec<u32> = (0..count).collect();
        let all = upload_composite_buffer(device, "tc_seam_crossing_all", bytemuck::cast_slice(&all), storage | wgpu::BufferUsages::INDEX)?;
        let values = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tc_seam_crossing_values"),
            size: (u64::from(count) * VALUE_BYTES).max(VALUE_BYTES),
            usage: storage | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let targets = shown.iter().map(|&[texel, _]| texel).collect();

        // A reduced display copies each source's composite at full resolution
        let sources = if shift > 0 { Some(ResidentSources::new(device, &shown, set_width)?) } else { None };
        Ok(Self {
            list: Arc::downgrade(list),
            shift,
            pairs,
            values,
            all,
            count,
            targets,
            width,
            by_tile,
            bounds: CompositeRegion::from_pixels(min, max),
            sources,
        })
    }

    /// Bytes `pairs` pairs hold on the device, at a display halved `shift` times
    pub(super) fn bytes_for(pairs: u64, shift: u32) -> u64 {
        pairs.saturating_mul(PAIR_BYTES + if shift > 0 { SLOT_BYTES + ENTRY_BYTES } else { 0 })
    }

    /// Whether this holds `list` as a display halved `shift` times shows it
    pub(super) fn holds(&self, list: &Arc<CrossedList>, shift: u32) -> bool {
        self.shift == shift && self.list.ptr_eq(&Arc::downgrade(list))
    }

    /// Whether its padding map is gone
    pub(super) fn orphaned(&self) -> bool {
        self.list.strong_count() == 0
    }

    /// Bytes its buffers hold on the device
    pub(super) fn bytes(&self) -> u64 {
        self.pairs.size() + self.values.size() + self.all.size() + self.sources.as_ref().map_or(0, ResidentSources::bytes)
    }

    /// The pairs a composite of `regions` (set texels, none: the whole set) changes, those whose
    /// padding texel was drawn again or whose source changed, whole tiles of them; None when it
    /// changes none
    pub(super) fn select(&self, device: &wgpu::Device, regions: &[CompositeRegion]) -> Result<Option<SelectedPairs>, String> {
        if regions.is_empty() {
            return Ok((self.count != 0).then(|| SelectedPairs { indices: self.all.clone(), count: self.count, written: self.bounds, pairs: None }));
        }

        // The composite redraws each display texel a region meets, whole 2^shift blocks, filed under each block's first texel
        let block = 1u32 << self.shift;
        let mut selected: Vec<u32> = Vec::new();
        for region in regions.iter().filter(|region| region.min[0] < region.max[0] && region.min[1] < region.max[1]) {
            let region =
                CompositeRegion::from_pixels(region.min.map(|side| side & !(block - 1)), region.max.map(|side| side.saturating_add(block - 1) & !(block - 1)));
            let last = region.max.map(|side| side.saturating_sub(1) / TILE);
            for ty in region.min[1] / TILE..=last[1] {
                for tx in region.min[0] / TILE..=last[0] {
                    selected.extend(self.by_tile.get(&(tx, ty)).into_iter().flatten());
                }
            }
        }
        selected.sort_unstable();
        selected.dedup();
        if selected.is_empty() {
            return Ok(None);
        }

        let (mut min, mut max) = ([u32::MAX; 2], [0; 2]);
        for &index in &selected {
            let texel = self.targets[index as usize];
            let at = [texel % self.width, texel / self.width];
            min = [min[0].min(at[0]), min[1].min(at[1])];
            max = [max[0].max(at[0] + 1), max[1].max(at[1] + 1)];
        }
        let count = u32::try_from(selected.len()).map_err(|_| "Too many texels pad across UV seams for the GPU.")?;
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDEX;
        let indices = upload_composite_buffer(device, "tc_seam_crossing_selected", bytemuck::cast_slice(&selected), usage)?;
        Ok(Some(SelectedPairs { indices, count, written: CompositeRegion::from_pixels(min, max), pairs: Some(selected) }))
    }
}
