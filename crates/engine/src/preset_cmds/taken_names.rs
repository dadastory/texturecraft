use std::collections::HashSet;

/// The names (trimmed, lowercase) and file keys of the presets a library read so far
#[derive(Default)]
pub(super) struct TakenNames {
    pub(super) names: HashSet<String>,
    pub(super) keys: HashSet<String>,
}
