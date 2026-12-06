use std::sync::Arc;

use super::CompositeRegion;

/// The sources a reduced display's update copies, whose composite is evaluated at full resolution
pub(super) struct ExactSources {
    /// Each pair's source slot
    pub(super) pair_slots: wgpu::Buffer,
    /// (source texel, slot) of the sources the update reads, ascending by texel
    pub(super) entries: wgpu::Buffer,
    /// The set texels of those sources, ascending
    pub(super) texels: Arc<Vec<u32>>,
    /// Rectangles holding them, to composite at full resolution
    pub(super) regions: Vec<CompositeRegion>,
    /// The slots of every source of the display, which the gathered words are indexed by
    pub(super) slot_count: u32,
}
