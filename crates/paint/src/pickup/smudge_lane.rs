use super::{BTreeMap, Channel, StampSource, TileImage};

/// One symmetry copy's trail of a smudge a GPU brush painted so far (the stroke's only trail
/// unless copies drag their own): its previous stamp center and, for an isolated copy, its own
/// alpha and carried values, for a CPU stroke that continues it.
#[derive(Clone, Debug)]
pub struct SmudgeLane {
    pub source: Option<StampSource>,
    pub previous: Option<[f32; 2]>,
    pub carried: Option<(TileImage, BTreeMap<Channel, TileImage>)>,
    /// With per-channel coverage ([`super::SmudgeSource::coverage`]): the copy's alpha per channel
    pub alphas: BTreeMap<Channel, TileImage>,
}
