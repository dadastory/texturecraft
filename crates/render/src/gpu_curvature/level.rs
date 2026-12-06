#[derive(Clone, Copy)]
pub(super) struct Level {
    pub(super) radius: u32,
    pub(super) step: u32,
    pub(super) rect: [u32; 4],
}
