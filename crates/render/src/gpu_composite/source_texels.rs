use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use texturecraft_texel::TILE;

use super::CompositeRegion;

/// The set texels a reduced display's seam copy reads, each once: the composite at those texels
/// has to be evaluated at full resolution, as the display only holds each block's first texel
pub(super) struct SourceTexels {
    /// The source texel indices of the set, ascending; a texel's place here is its slot
    pub(super) texels: Arc<Vec<u32>>,
    /// The slot of each shown pair's source
    pub(super) pair_slots: Vec<u32>,
}

impl SourceTexels {
    /// The sources of `shown` pairs (`SeamCrossings::shown`)
    pub(super) fn new(shown: &[[u32; 2]]) -> Self {
        let mut texels: Vec<u32> = shown.iter().map(|&[_, source]| source).collect();
        texels.sort_unstable();
        texels.dedup();
        let pair_slots = shown.iter().map(|&[_, source]| texels.binary_search(&source).map_or(0, |slot| slot as u32)).collect();
        Self { texels: Arc::new(texels), pair_slots }
    }

    /// The slots, ascending, the `selected` pairs read
    pub(super) fn slots_of(&self, selected: &[u32]) -> Vec<u32> {
        let mut slots: Vec<u32> = selected.iter().filter_map(|&pair| self.pair_slots.get(pair as usize).copied()).collect();
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    /// The 64-texel tiles of a `width` texel wide set that hold `texels`
    pub(super) fn tiles(texels: impl IntoIterator<Item = u32>, width: u32) -> BTreeSet<(u32, u32)> {
        let width = width.max(1);
        texels.into_iter().map(|texel| (texel / width / TILE, texel % width / TILE)).collect()
    }

    /// Rectangles covering exactly the tiles that hold `texels`: the tiles of a row that touch are
    /// one run, and equal runs of neighbouring rows are one rectangle
    pub(super) fn regions(texels: impl IntoIterator<Item = u32>, width: u32) -> Vec<CompositeRegion> {
        // (first tile, tile after the last, first row, row after the last)
        let mut rectangles: Vec<[u32; 4]> = Vec::new();
        let mut latest: HashMap<(u32, u32), usize> = HashMap::new();
        let mut run: Option<(u32, u32, u32)> = None;
        let mut close = |run: (u32, u32, u32), rectangles: &mut Vec<[u32; 4]>| {
            let (row, first, end) = run;
            match latest.get(&(first, end)).copied().filter(|&at| rectangles[at][3] == row) {
                Some(at) => rectangles[at][3] = row + 1,
                None => {
                    rectangles.push([first, end, row, row + 1]);
                    latest.insert((first, end), rectangles.len() - 1);
                }
            }
        };
        for (row, column) in Self::tiles(texels, width) {
            run = match run {
                Some((same, first, end)) if same == row && end == column => Some((row, first, column + 1)),
                Some(finished) => {
                    close(finished, &mut rectangles);
                    Some((row, column, column + 1))
                }
                None => Some((row, column, column + 1)),
            };
        }
        if let Some(finished) = run {
            close(finished, &mut rectangles);
        }
        rectangles.into_iter().map(|[first, end, top, bottom]| CompositeRegion::from_pixels([first * TILE, top * TILE], [end * TILE, bottom * TILE])).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: u32 = 512;

    /// The texel index of the first texel of tile (`column`, `row`)
    fn tile(column: u32, row: u32) -> u32 {
        row * TILE * WIDTH + column * TILE
    }

    /// Pairs padding in tile 0 from sources in tiles 3 and 4, and in tile 1 from tile 5
    fn shown() -> Vec<[u32; 2]> {
        vec![[0, tile(3, 0) + 7], [1, tile(3, 0) + 7], [2, tile(4, 0)], [tile(1, 0), tile(5, 1)]]
    }

    #[test]
    fn pairs_with_the_same_source_share_a_slot() {
        let sources = SourceTexels::new(&shown());

        assert_eq!(*sources.texels, vec![tile(3, 0) + 7, tile(4, 0), tile(5, 1)]);
        assert_eq!(sources.pair_slots, vec![0, 0, 1, 2]);
    }

    #[test]
    fn an_update_needs_only_the_sources_of_its_selected_pairs() {
        let sources = SourceTexels::new(&shown());

        assert_eq!(sources.slots_of(&[1, 0]), vec![0]);
        assert_eq!(sources.slots_of(&[3, 2]), vec![1, 2]);
        assert!(sources.slots_of(&[]).is_empty());
    }

    #[test]
    fn source_regions_cover_exactly_the_tiles_holding_sources() {
        let texels = [tile(0, 0), tile(1, 0), tile(2, 0), tile(0, 1) + 5, tile(1, 1), tile(2, 1), tile(5, 3), tile(3, 0)];

        let regions = SourceTexels::regions(texels, WIDTH);

        let rectangle = |first: [u32; 2], end: [u32; 2]| CompositeRegion::from_pixels(first.map(|tile| tile * TILE), end.map(|tile| tile * TILE));
        assert_eq!(regions, vec![rectangle([0, 0], [4, 1]), rectangle([0, 1], [3, 2]), rectangle([5, 3], [6, 4])]);
    }

    #[test]
    fn a_partial_update_composites_only_the_tiles_of_its_pairs_sources() {
        let sources = SourceTexels::new(&shown());
        let needed = sources.slots_of(&[3]);

        let regions = SourceTexels::regions(needed.iter().map(|&slot| sources.texels[slot as usize]), WIDTH);

        assert_eq!(regions, vec![CompositeRegion::from_pixels([5 * TILE, TILE], [6 * TILE, 2 * TILE])]);
    }
}
