use super::{Arc, Channel, PickupSnapshot, TileImage};

/// What a smudge stroke reads, for a GPU brush that drags it stamp by stamp: the strength, whether
/// every symmetry copy drags its own trail ([`super::Pickup::isolate_copies`]), and per carried channel (in
/// the order of [`super::Pickup::values`]) the source as encoded values, every tile with covered texels
/// present (absent ones hold the channel's default).
#[derive(Clone, Debug)]
pub struct SmudgeSource {
    pub strength: f32,
    pub isolated: bool,
    pub channels: Vec<(Channel, TileImage)>,
    /// A source the GPU composites itself from these inputs (the document's composite or a
    /// mask's values): `channels` then only name the channels, their images hold no tiles
    pub composited: Option<Arc<PickupSnapshot>>,
    /// A layer's own paint or a cloned layer: per carried channel (in the order of `channels`)
    /// the source's coverage, which weighs that channel's deposits, each channel keeping its own
    /// stroke alpha (None: every channel reads fully and shares the stroke alpha)
    pub coverage: Option<Vec<TileImage>>,
    /// A clone whose channels differ in coverage, painted stamp by stamp: it reads the source
    /// this many texels away and never what the stroke deposited (None: a smudge)
    pub clone_offset: Option<[i64; 2]>,
}
