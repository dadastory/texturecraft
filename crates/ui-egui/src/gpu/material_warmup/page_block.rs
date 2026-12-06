use super::{CompositeRegion, Extent, MATERIAL_CACHE_PAGE, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageBlock {
    pub(super) first: [u32; 2],
    pub(super) last: [u32; 2],
}

impl PageBlock {
    pub(super) fn new((x, y): Page) -> Self {
        Self { first: [x, y], last: [x, y] }
    }

    pub(super) fn aligned((x, y): Page, limits: [u32; 2]) -> Self {
        let first = [x / limits[0] * limits[0], y / limits[1] * limits[1]];
        Self { first, last: [first[0] + limits[0] - 1, first[1] + limits[1] - 1] }
    }

    pub(super) fn contains(self, (x, y): Page) -> bool {
        (self.first[0]..=self.last[0]).contains(&x) && (self.first[1]..=self.last[1]).contains(&y)
    }

    pub(super) fn pages(self) -> impl Iterator<Item = Page> {
        (self.first[1]..=self.last[1]).flat_map(move |y| (self.first[0]..=self.last[0]).map(move |x| (x, y)))
    }

    pub(super) fn smaller(self) -> Option<[u32; 2]> {
        let mut size = [self.last[0] - self.first[0] + 1, self.last[1] - self.first[1] + 1];
        let axis = usize::from(size[1] > size[0]);
        if size[axis] == 1 {
            return None;
        }

        size[axis] = size[axis].div_ceil(2);
        Some(size)
    }

    pub(super) fn region(self, (width, height): Extent, shift: u32) -> CompositeRegion {
        CompositeRegion::from_pixels(
            self.first.map(|page| (page * MATERIAL_CACHE_PAGE) << shift),
            [(((self.last[0] + 1) * MATERIAL_CACHE_PAGE).min(width)) << shift, (((self.last[1] + 1) * MATERIAL_CACHE_PAGE).min(height)) << shift],
        )
    }
}
