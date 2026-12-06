use crate::gpu_composite::CompositeRegion;

/// The level-zero texels whose mip chain is stale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MipsDirty {
    #[default]
    Clean,
    Region(CompositeRegion),
    Separate([CompositeRegion; 2]),
    All,
}

impl MipsDirty {
    pub(crate) fn regions(&self) -> &[CompositeRegion] {
        match self {
            Self::Region(region) => std::slice::from_ref(region),
            Self::Separate(regions) => regions,
            Self::Clean | Self::All => &[],
        }
    }

    pub(crate) fn include(&mut self, region: CompositeRegion) {
        let touches = |a: CompositeRegion, b: CompositeRegion| (0..2).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i]);
        let pair = |a: CompositeRegion, b: CompositeRegion| {
            if touches(a, b) { Self::Region(a.union(b)) } else { Self::Separate([a, b]) }
        };
        *self = match *self {
            Self::Clean => Self::Region(region),
            Self::Region(a) => pair(a, region),
            Self::Separate([a, b]) if touches(a, region) => pair(a.union(region), b),
            Self::Separate([a, b]) if touches(b, region) => pair(a, b.union(region)),
            Self::Separate([a, b]) => Self::Region(a.union(b).union(region)),
            Self::All => Self::All,
        };
    }

    pub(crate) fn merge(&mut self, other: Self) {
        if other == Self::All {
            *self = Self::All;
        } else {
            for &region in other.regions() {
                self.include(region);
            }
        }
    }

    pub(crate) fn next_level(self, width: u32, height: u32) -> Self {
        if self == Self::All {
            return Self::All;
        }

        let mut next = Self::Clean;
        for region in self.regions() {
            // Bilinear sampling at an odd mip dimension can reach beyond a 2×2 parent
            let size = [width, height];
            let min = std::array::from_fn(|i| (region.min[i] / 2).saturating_sub(1).min(size[i] - 1));
            let max = std::array::from_fn(|i| (region.max[i].div_ceil(2) + 1).clamp(min[i] + 1, size[i]));
            next.include(CompositeRegion { min, max });
        }
        next
    }
}
