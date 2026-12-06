use super::BTreeSet;

/// Work left in the viewport after a stroke committed or was cancelled.
pub(crate) struct DisplayStrokeEnd {
    pub id: u64,
    pub ts: usize,
    pub previous_revision: u64,
    pub revision: u64,
    pub tiles: BTreeSet<(u32, u32)>,
    /// The other texture sets the stroke fed: set, revision before and revision after.
    pub fed: Vec<(usize, u64, u64)>,
}
