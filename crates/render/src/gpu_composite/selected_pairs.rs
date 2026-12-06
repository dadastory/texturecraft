use super::CompositeRegion;

/// The pairs an update copies again
pub(super) struct SelectedPairs {
    /// Their numbers, as an index buffer
    pub(super) indices: wgpu::Buffer,
    pub(super) count: u32,
    /// The display texels they write
    pub(super) written: CompositeRegion,
    /// Their numbers on the host; none for every pair
    pub(super) pairs: Option<Vec<u32>>,
}
