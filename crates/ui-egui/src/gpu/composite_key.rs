/// A viewport composite belongs to one document state and display size.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CompositeKey {
    pub(super) mesh: u64,
    pub(super) revision: u64,
    pub(super) size: (u32, u32),
    pub(super) shift: u32,
}
