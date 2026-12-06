use super::TILE;

/// Inclusive origin and exclusive end of a material update, in document texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositeRegion {
    pub(crate) min: [u32; 2],
    pub(crate) max: [u32; 2],
}

impl CompositeRegion {
    /// Bounds in document texels, with an exclusive upper corner.
    pub fn from_pixels(min: [u32; 2], max: [u32; 2]) -> Self {
        Self { min, max }
    }

    pub fn from_tiles(tiles: impl IntoIterator<Item = (u32, u32)>) -> Option<Self> {
        let last_tile = u32::MAX / TILE;
        let mut tiles = tiles.into_iter().filter(|&(x, y)| x <= last_tile && y <= last_tile);
        let (x, y) = tiles.next()?;
        let mut first = [x, y];
        let mut last = first;
        for (x, y) in tiles {
            first = [first[0].min(x), first[1].min(y)];
            last = [last[0].max(x), last[1].max(y)];
        }

        Some(Self { min: first.map(|tile| tile * TILE), max: last.map(|tile| (tile * TILE).saturating_add(TILE)) })
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self { min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])], max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])] }
    }

    pub fn expanded(self, texels: u32) -> Self {
        Self { min: self.min.map(|x| x.saturating_sub(texels)), max: self.max.map(|x| x.saturating_add(texels)) }
    }

    pub fn bounds(self) -> ([u32; 2], [u32; 2]) {
        (self.min, self.max)
    }

    pub(crate) fn viewport(self, shift: u32, size: (u32, u32)) -> Self {
        let sample_step = 1 << shift;
        let max = [self.max[0].div_ceil(sample_step).min(size.0), self.max[1].div_ceil(sample_step).min(size.1)];

        Self { min: self.min.map(|origin| origin >> shift), max }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompositeRegion, TILE};

    #[test]
    fn a_downscaled_update_includes_samples_in_the_filter_halo() {
        let region = CompositeRegion::from_tiles([(0, 0)]).unwrap().expanded(1);
        let scale_shift = 1;
        let edge_sample = TILE >> scale_shift;

        let (_, end) = region.viewport(scale_shift, (TILE, TILE)).bounds();

        assert!(edge_sample < end[0] && edge_sample < end[1]);
        assert!((end[0] << scale_shift) >= region.max[0]);
    }

    #[test]
    fn tile_bounds_preserve_representable_tiles_at_the_coordinate_limit() {
        let last_column = u32::MAX / TILE;
        let tiles = [(last_column + 1, 0), (last_column, 2), (last_column - 1, 1)];

        let bounds = CompositeRegion::from_tiles(tiles).unwrap().bounds();

        assert_eq!(bounds, ([(last_column - 1) * TILE, TILE], [u32::MAX, 3 * TILE]));
        assert!(CompositeRegion::from_tiles([(0, last_column + 1)]).is_none());
    }
}
