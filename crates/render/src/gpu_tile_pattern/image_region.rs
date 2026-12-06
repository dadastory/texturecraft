#[derive(Clone, Copy, Default)]
pub(super) struct ImageRegion {
    pub(super) origin: [u32; 3],
    pub(super) size: [u32; 2],
}
