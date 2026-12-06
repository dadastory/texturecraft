//! A texture set's UV padding: from island edges, and across seams for the texels past one

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use texturecraft_core::{Channel, ChannelKind, UvPaddingMode};
use texturecraft_texel::TILE;
use texturecraft_texel::dilate::DilationMap;

use crate::SeamPaddingInput;
use crate::seam_padding::{cross_seams, seam_reach};

/// A texture set's padding: `flat` for every texel, with the few texels past a seam listed apart in `crossed` by row
#[derive(Clone, Debug, PartialEq)]
pub struct PaddingMaps {
    /// Padding from island edges (2D), which tangent-space normals always take: a normal turns with its island, so it can't continue across a seam
    pub flat: DilationMap,
    /// Across seams (3D): (texel, source texel) indices of the padding texels that continue from a seam's other side, sorted by texel; shared so a GPU display can upload it once
    pub crossed: Arc<Vec<(u32, u32)>>,
    /// Where each row's texels start in `crossed`, one more than the rows (empty without any), so a lookup searches one row
    pub(crate) row_starts: Vec<u32>,
    /// For each tile holding a seam's far side, the tiles whose padding continues from it, so a change there repads them however far they are
    pub(crate) crossed_into: BTreeMap<(u32, u32), BTreeSet<(u32, u32)>>,
}

impl PaddingMaps {
    /// A padding map without seam continuation.
    pub fn from_flat(flat: DilationMap) -> Self {
        Self { flat, crossed: Arc::default(), row_starts: Vec::new(), crossed_into: BTreeMap::new() }
    }

    /// Bytes in the dense map, sparse seam arrays, and tile-index entries.
    pub fn bytes(&self) -> usize {
        self.flat.src.capacity() * size_of::<u32>()
            + self.crossed.capacity() * size_of::<(u32, u32)>()
            + self.row_starts.capacity() * size_of::<u32>()
            + (self.crossed_into.len() + self.crossed_into.values().map(BTreeSet::len).sum::<usize>()) * size_of::<(u32, u32)>()
    }

    /// The padding for `mode`: `covered` texels of a `width × height` set padded up to `max_dist` texels inside each `block`
    pub fn new(
        mode: UvPaddingMode,
        covered: &[bool],
        (width, height): (u32, u32),
        max_dist: Option<u32>,
        block: (u32, u32),
        seams: Option<&SeamPaddingInput<'_>>,
    ) -> PaddingMaps {
        let flat = DilationMap::in_rectangular_blocks(covered, width, height, max_dist, block);
        let reach = seam_reach((width, height), block);
        let crossed = seams
            .filter(|_| mode == UvPaddingMode::Space3d)
            .map_or_else(Vec::new, |seams| cross_seams(&flat, max_dist.map_or(reach, |distance| distance.min(reach)), block, seams));
        let row_starts =
            if crossed.is_empty() { Vec::new() } else { (0..=height).map(|y| crossed.partition_point(|(texel, _)| *texel < y * width) as u32).collect() };
        let tile_of = |texel: u32| ((texel % width) / TILE, (texel / width) / TILE);
        let mut crossed_into: BTreeMap<(u32, u32), BTreeSet<(u32, u32)>> = BTreeMap::new();
        for &(texel, source) in &crossed {
            crossed_into.entry(tile_of(source)).or_default().insert(tile_of(texel));
        }
        PaddingMaps { flat, crossed: Arc::new(crossed), row_starts, crossed_into }
    }

    /// The tiles whose padding continues across a seam from texels in `tile`
    pub fn tiles_crossed_from(&self, tile: (u32, u32)) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.crossed_into.get(&tile).into_iter().flatten().copied()
    }

    /// Texels across and down
    pub fn size(&self) -> (u32, u32) {
        (self.flat.width, self.flat.height)
    }

    /// Whether `channel` pads across seams; tangent-space normals pad from island edges
    pub fn crosses_seams(channel: Channel) -> bool {
        channel.kind() != ChannelKind::NormalMap
    }

    /// The covered texel padding (x, y), itself when covered; `across_seams` takes the seams' other sides
    pub fn source(&self, across_seams: bool, x: u32, y: u32) -> Option<(u32, u32)> {
        let source = self.flat.source(x, y)?;
        if !across_seams || source == (x, y) {
            return Some(source);
        }

        let (texel, width) = (y * self.flat.width + x, self.flat.width);
        let row = match (self.row_starts.get(y as usize), self.row_starts.get(y as usize + 1)) {
            (Some(&start), Some(&end)) => self.crossed.get(start as usize..end as usize).unwrap_or_default(),
            _ => &[],
        };
        match row.binary_search_by_key(&texel, |(crossed_texel, _)| *crossed_texel) {
            Ok(found) => row.get(found).map(|(_, crossed_source)| (crossed_source % width, crossed_source / width)),
            Err(_) => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use texturecraft_geom::glam::Vec2;
    use texturecraft_geom::{NO_TRI, TrianglePartition, UvSeam, UvSeamSide, primitives};

    use super::*;
    use crate::seam_padding::SEAM_REACH;

    /// Two islands of one 3D edge: the left one's right side is the right one's left side
    fn two_islands() -> (Vec<bool>, Vec<UvSeam>) {
        let (width, height) = (32u32, 8u32);
        let covered = (0..width * height).map(|i| matches!(i % width, 4..=11 | 20..=27)).collect();
        let at = |x: f32, y: f32| Vec2::new(x / width as f32, y / height as f32);
        let left = UvSeamSide { triangle: 0, start: at(12.0, 0.0), end: at(12.0, 8.0), interior: at(4.0, 0.0) };
        let right = UvSeamSide { triangle: 1, start: at(20.0, 0.0), end: at(20.0, 8.0), interior: at(28.0, 0.0) };
        (covered, vec![UvSeam { sides: [left, right] }])
    }

    fn islands(seams: Vec<UvSeam>, triangles: &[u32]) -> SeamPaddingInput<'_> {
        // A synthetic raster supplies its island ids directly
        let mesh = primitives::plane(1.0, 2);
        let partition = TrianglePartition::new(&mesh, 0, |_, _| Vec::<u32>::new());
        SeamPaddingInput::new(seams, triangles, partition)
    }

    #[test]
    fn a_flat_seam_keeps_the_last_row_within_its_reach() {
        let (width, height) = (128, 128);
        let at = |x: f32, y: f32| Vec2::new(x / width as f32, y / height as f32);

        // The length rounds the normalized edge slightly below one
        let near = UvSeamSide { triangle: 0, start: at(1.0, 32.5), end: at(16.25, 32.5), interior: at(1.0, 40.0) };
        let far = UvSeamSide { triangle: 1, start: at(65.0, 32.5), end: at(80.25, 32.5), interior: at(65.0, 100.0) };
        let triangles: Vec<_> = (0..width * height)
            .map(|index| match (index % width, index / width) {
                (1..=15, 32..=39) => 0,
                (65..=79, 32..=99) => 1,
                _ => NO_TRI,
            })
            .collect();
        let covered: Vec<_> = triangles.iter().map(|&triangle| triangle != NO_TRI).collect();
        let seams = islands(vec![UvSeam { sides: [near, far] }], &triangles);

        let padding = PaddingMaps::new(UvPaddingMode::Space3d, &covered, (width, height), Some(SEAM_REACH), (64, height), Some(&seams));

        assert!(padding.source(true, 15, 0).is_some_and(|(x, _)| x >= 64), "the boundary row borrows from the far island");
        assert!(padding.source(false, 15, 0).is_some_and(|(x, _)| x < 64), "flat padding still uses the near island");
    }

    #[test]
    fn the_reach_across_a_seam_grows_with_the_resolution() {
        let reach = |side: u32| seam_reach((side, side), (side, side));

        assert_eq!(reach(1024), reach(2048), "small sets keep the base reach");
        assert!(reach(8192) > reach(4096) && reach(4096) > reach(2048));
        assert_eq!(seam_reach((8192, 8192), (0, 0)), reach(8192), "no tiles: the whole side counts");
    }

    #[test]
    fn padding_far_from_a_seam_still_continues_from_its_other_side_in_a_large_set() {
        let (width, height) = (4096, 8);
        let at = |x: f32, y: f32| Vec2::new(x / width as f32, y / height as f32);

        // The islands share a seam between x = 108 and x = 3000
        let left = UvSeamSide { triangle: 0, start: at(108.0, 0.0), end: at(108.0, 8.0), interior: at(100.0, 0.0) };
        let right = UvSeamSide { triangle: 1, start: at(3000.0, 0.0), end: at(3000.0, 8.0), interior: at(3100.0, 0.0) };
        let triangles: Vec<_> = (0..width * height)
            .map(|index| match index % width {
                100..=107 => 0,
                3000..=3099 => 1,
                _ => NO_TRI,
            })
            .collect();
        let covered: Vec<_> = triangles.iter().map(|&triangle| triangle != NO_TRI).collect();
        let seams = islands(vec![UvSeam { sides: [left, right] }], &triangles);

        let padding = PaddingMaps::new(UvPaddingMode::Space3d, &covered, (width, height), None, (width, height), Some(&seams));

        // More than the base reach from the seam, within the reach of this size
        let beyond_base_reach = 108 + SEAM_REACH + SEAM_REACH / 2;

        assert!(padding.source(true, beyond_base_reach, 3).is_some_and(|(x, _)| x >= 3000), "continues from the far island");
        assert!(padding.source(false, beyond_base_reach, 3).is_some_and(|(x, _)| x < 3000), "flat padding uses the near island");
        let beyond_reach = 108 + seam_reach((width, height), (width, height)) + SEAM_REACH;

        assert!(padding.source(true, beyond_reach, 3).is_some_and(|(x, _)| x < 3000), "past the reach it falls back to the near island");
    }

    #[test]
    fn padding_stops_at_the_far_islands_edge() {
        let (_, seams) = two_islands();
        let (width, height) = (32, 8);
        for (gap, far_strip) in [(false, 2), (true, 2), (true, 1)] {
            let triangles: Vec<_> = (0..width * height)
                .map(|pixel| match pixel % width {
                    4..=11 => 0,
                    20..=21 => 1,
                    22 if gap => NO_TRI,
                    22..=27 => far_strip,
                    _ => NO_TRI,
                })
                .collect();
            let covered: Vec<_> = triangles.iter().map(|id| *id != NO_TRI).collect();
            let input = islands(seams.clone(), &triangles);

            let padding = PaddingMaps::new(UvPaddingMode::Space3d, &covered, (width, height), Some(4), (0, 0), Some(&input));

            assert_eq!(padding.source(true, 13, 3), Some((21, 3)), "a texel inside the far island continues the seam");
            assert_eq!(padding.source(true, 15, 3), padding.source(false, 15, 3), "another island is out of reach even with no texel gap");
        }
    }

    #[test]
    fn padding_past_a_seam_continues_from_its_other_side_and_normals_stay_flat() {
        let (covered, seams) = two_islands();
        let triangles: Vec<_> = (0..32 * 8)
            .map(|pixel| match pixel % 32 {
                4..=11 => 0,
                20..=27 => 1,
                _ => NO_TRI,
            })
            .collect();
        let input = islands(seams, &triangles);

        let space_3d = PaddingMaps::new(UvPaddingMode::Space3d, &covered, (32, 8), Some(4), (0, 0), Some(&input));
        let space_2d = PaddingMaps::new(UvPaddingMode::Space2d, &covered, (32, 8), Some(4), (0, 0), Some(&input));
        let island = |padding: &PaddingMaps, across_seams: bool, x: u32| {
            padding.source(across_seams, x, 3).map(|(source_x, _)| if source_x < 16 { "left" } else { "right" })
        };

        // Just right of the left island, then just left of the right island
        assert_eq!((island(&space_3d, true, 13), island(&space_3d, true, 18)), (Some("right"), Some("left")));
        assert_eq!((island(&space_2d, true, 13), island(&space_2d, true, 18)), (Some("left"), Some("right")));
        assert_eq!((island(&space_3d, false, 13), island(&space_3d, false, 18)), (Some("left"), Some("right")));
        assert!(PaddingMaps::crosses_seams(Channel::BaseColor) && !PaddingMaps::crosses_seams(Channel::Normal));

        // Away from the seam, both modes pad from the near island, and only texels between the islands are kept apart
        assert_eq!(island(&space_3d, true, 2), Some("left"));
        assert!(!space_3d.crossed.is_empty() && space_2d.crossed.is_empty());
        assert!(space_3d.crossed.iter().all(|(texel, _)| (12..20).contains(&(texel % 32))));
    }
}
