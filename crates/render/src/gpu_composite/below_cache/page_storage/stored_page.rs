use super::PageLayout;

pub(in super::super::super) struct StoredPage {
    // The compressed pages prepared together share one allocation
    pub(super) packed: wgpu::Buffer,
    pub(super) layout: PageLayout,
    pub(super) planes: u32,
}

impl StoredPage {
    pub(in super::super) fn can_restore_together(&self, next: &Self, distance: u32) -> bool {
        self.packed == next.packed && self.layout.size == next.layout.size && next.layout.header == self.layout.header + distance * self.planes * 2
    }

    pub(in super::super::super) fn allocation(&self) -> &wgpu::Buffer {
        &self.packed
    }

    pub(in super::super::super) fn use_allocation(&mut self, packed: wgpu::Buffer) {
        self.packed = packed;
    }
}
