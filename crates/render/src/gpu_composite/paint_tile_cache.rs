use std::collections::HashMap;

use texturecraft_texel::{TILE_AREA, TileData, TileImage};

use crate::paint_window::TileWindow;

use super::paint_tile_plan::PaintTilePlan;

/// Paint tiles kept on the device between the composites of a moving region, such as a stroke's.
/// The layout is [`TileWindow::pack`]'s: an offset per image, then the image's tile table. Here
/// the tables point at tiles that stay resident, so an overlapping window uploads only the tiles
/// it adds. A tile is found by its shared CPU allocation, which the cache holds: any CPU write
/// then makes a new allocation, and the changed tile uploads again.
pub(super) struct PaintTileCache {
    buffer: wgpu::Buffer,
    /// Words of the image offsets and tables, room for a window over every tile of the set
    base: u64,
    capacity: u64,
    next: u64,
    tiles: HashMap<usize, (TileData, u32)>,
}

fn base_words(images: &[TileImage]) -> u64 {
    let images_len = images.len().max(1) as u64;
    let tiles = images.iter().map(|image| u64::from(image.tiles_x()) * u64::from(image.tiles_y())).max().unwrap_or(0);
    images_len + images_len * tiles
}

impl PaintTileCache {
    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    /// The upload of `window` over `images`, or `None` when the window does not fit the cache:
    /// the caller then uploads the window directly, without starting the cache over, and lets
    /// the next window build a cache of its own size
    pub(super) fn plan(cache: Option<&Self>, images: &[TileImage], window: TileWindow, limit: u64) -> Option<PaintTilePlan> {
        let base = base_words(images);

        // A buffer above the current limit (a lowered budget) is not reused
        let cache = cache.filter(|cache| cache.base == base && cache.capacity <= limit);
        let tiles = || images.iter().flat_map(move |image| (0..window.size[1]).flat_map(move |y| (0..window.size[0]).map(move |x| (image, x, y))));

        // The words the window's tiles reach to, from `start`, besides those `known` holds
        let needed = |known: Option<&HashMap<usize, (TileData, u32)>>, start: u64| {
            let mut placed = std::collections::HashSet::new();
            tiles()
                .filter_map(|(image, x, y)| Some((image, std::sync::Arc::as_ptr(image.tile_handle(x + window.origin[0], y + window.origin[1])?) as usize)))
                .filter(|(_, key)| !known.is_some_and(|known| known.contains_key(key)) && placed.insert(*key))
                .fold(start, |next, (image, _)| next + (TILE_AREA * image.comps() / 2) as u64)
        };
        let fill = |known: Option<&HashMap<usize, (TileData, u32)>>, start: u64| {
            let mut plan = PaintTilePlan { header: vec![0; images.len().max(1)], fresh: Vec::new(), added: Vec::new(), start, next: start, restart: None };
            let mut placed = HashMap::new();
            for (i, image) in images.iter().enumerate() {
                plan.header[i] = plan.header.len() as u32;
                let table = plan.header.len();
                plan.header.resize(table + (window.size[0] * window.size[1]) as usize, 0);
                for y in 0..window.size[1] {
                    for x in 0..window.size[0] {
                        let Some(tile) = image.tile_handle(x + window.origin[0], y + window.origin[1]) else { continue };
                        let key = std::sync::Arc::as_ptr(tile) as usize;
                        let offset = match known.and_then(|known| known.get(&key)).or_else(|| placed.get(&key)) {
                            Some((_, offset)) => *offset,
                            None => {
                                let offset = u32::try_from(plan.next).ok()?;
                                plan.next += (TILE_AREA * image.comps() / 2) as u64;
                                pack_tile(tile, &mut plan.fresh);
                                placed.insert(key, (tile.clone(), offset));
                                plan.added.push((tile.clone(), offset));
                                offset
                            }
                        };
                        plan.header[table + (y * window.size[0] + x) as usize] = offset;
                    }
                }
            }
            (plan.header.len() as u64 <= base).then_some(plan)
        };

        let Some(cache) = cache else {
            let alone = needed(None, base);

            // A new cache, with room for the tiles of later overlapping windows
            if alone > limit {
                return None;
            }

            let capacity = alone.saturating_mul(2).next_power_of_two().min(limit);
            let mut plan = fill(None, base)?;
            plan.restart = Some(Some(capacity));
            return Some(plan);
        };

        if needed(Some(&cache.tiles), cache.next) <= cache.capacity {
            return fill(Some(&cache.tiles), cache.next);
        }

        // Start over in the same buffer when the window alone fits it
        if needed(None, base) > cache.capacity {
            return None;
        }

        let mut plan = fill(None, base)?;
        plan.restart = Some(None);
        Some(plan)
    }

    /// Write `plan`, starting over first when it says so. A `preview` waits for earlier writes
    /// without holding the device.
    pub(super) fn upload(
        cache: &mut Option<Self>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: PaintTilePlan,
        staged: &mut u64,
        preview: bool,
    ) -> Result<(), String> {
        if let Some(restart) = plan.restart {
            let base = plan.start;
            match (restart, cache.as_mut()) {
                (None, Some(cache)) => {
                    cache.tiles.clear();
                    cache.next = base;
                    cache.base = base;
                }
                (capacity, _) => {
                    let capacity = capacity.unwrap_or(plan.next);
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("tc_composite_paint_tiles"),
                        size: capacity * 4,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    *cache = Some(Self { buffer, base, capacity, next: base, tiles: HashMap::new() });
                }
            }
        }
        let cache = cache.as_mut().ok_or("The paint tile cache is missing.")?;
        crate::gpu_memory::upload_budget::write_words(device, queue, false, staged, (&cache.buffer, 0, &plan.header), preview)?;
        if !plan.fresh.is_empty() {
            crate::gpu_memory::upload_budget::write_words(device, queue, false, staged, (&cache.buffer, plan.start * 4, &plan.fresh), preview)?;
        }
        cache.tiles.extend(plan.added.into_iter().map(|(tile, offset)| (std::sync::Arc::as_ptr(&tile) as usize, (tile, offset))));
        cache.next = plan.next;
        Ok(())
    }
}

fn pack_tile(tile: &[u16], output: &mut Vec<u32>) {
    #[cfg(target_endian = "little")]
    if let Ok(words) = bytemuck::try_cast_slice::<u16, u32>(tile) {
        output.extend_from_slice(words);
        return;
    }

    output.extend(tile.as_chunks::<2>().0.iter().map(|&[lo, hi]| u32::from(lo) | (u32::from(hi) << 16)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint_window::TileWindow;
    use texturecraft_texel::TILE;

    /// An overlapping second window uploads only the tiles it adds, a tile the CPU changed
    /// uploads again, and every table entry points at the tile's own words
    #[test]
    fn overlapping_windows_upload_only_new_and_changed_tiles() {
        let Some(gpu) = crate::gpu_composite::oracle::headless() else { return };
        let mut image = TileImage::new(8 * TILE, 8 * TILE, 4);
        for (x, y) in (0..8).flat_map(|y| (0..8).map(move |x| (x, y))) {
            image.tile_mut(x, y, &[x as u16, y as u16, 0, 1]);
        }
        let images = [image];
        let tile_words = TILE_AREA * 4 / 2;
        let mut cache = None;
        let mut upload = |images: &[TileImage], origin: [u32; 2]| {
            let window = TileWindow { origin, size: [3, 3] };
            let plan = PaintTileCache::plan(cache.as_ref(), images, window, u64::MAX >> 32).unwrap();
            let (header, fresh) = (plan.header.clone(), plan.fresh.len() / tile_words);
            PaintTileCache::upload(&mut cache, &gpu.device, &gpu.queue, plan, &mut 0, false).unwrap();
            (header, fresh)
        };

        assert_eq!(upload(&images, [0, 0]).1, 9);
        let (header, fresh) = upload(&images, [1, 0]);

        assert_eq!(fresh, 3, "the window moved by one tile column");

        let mut changed = images[0].clone();
        changed.tile_mut(2, 1, &[0; 4]).unwrap()[0] = 7;

        assert_eq!(upload(&[changed], [1, 0]).1, 1, "only the changed tile uploads again");

        // The tables of the first and second window share the overlapping tiles' words
        let entry = |header: &[u32], x: u32, y: u32| header[1 + (y * 3 + x) as usize];
        let (first, _) = upload(&images, [0, 0]);

        assert_eq!(entry(&first, 1, 0), entry(&header, 0, 0));

        // A whole image falls back to direct upload when even an empty cache is too small
        let whole = TileWindow { origin: [0, 0], size: [8, 8] };

        assert!(PaintTileCache::plan(cache.as_ref(), &images, whole, u64::MAX >> 32).is_none());
        assert!(PaintTileCache::plan(None, &images, whole, u64::MAX >> 32).is_some(), "without a cache it builds one of its size");

        // A 5 x 5 window fits the cache alone, not beside the tiles it holds: it starts over in place
        let wide = TileWindow { origin: [3, 3], size: [5, 5] };

        assert_eq!(PaintTileCache::plan(cache.as_ref(), &images, wide, u64::MAX >> 32).unwrap().restart, Some(None));
    }
}
