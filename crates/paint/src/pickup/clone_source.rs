use super::{Arc, Channel, PickupSnapshot, TileImage};

/// Where a clone stroke reads, for a GPU brush that weighs each dab by it and carries the source's
/// values at the offset: the texel offset and, when the stroke clones one layer, that layer's
/// coverage (None reads every covered texel fully).
#[derive(Clone, Debug)]
pub struct CloneSource {
    pub offset: [i64; 2],
    pub coverage: Option<TileImage>,
    /// Per carried channel (in the order of [`super::Pickup::values`]) the source as encoded values,
    /// every tile with covered texels present (absent ones hold the channel's default)
    pub channels: Vec<(Channel, TileImage)>,
    /// A source the GPU composites itself from these inputs (the document's composite, a mask's
    /// values or the brush material's fill): `channels` then only name the channels, their images
    /// hold no tiles
    pub composited: Option<Arc<PickupSnapshot>>,
}
