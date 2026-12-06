use super::WholePass;

/// The whole-set pre-pass of a program: the stages it evaluates (the whole-set stages and the
/// lower stages of their stacks), the whole-set stages whose outputs the bands read, and the
/// reach of the pre-pass fields.
#[derive(Debug, PartialEq)]
pub(super) struct WholeSet {
    pub(super) stages: Vec<usize>,
    pub(super) outputs: Vec<usize>,
    /// The outputs the band uniform names (indices into `outputs`): every output but a level
    /// stage, whose results follow its base stage's (P8)
    pub(super) entries: Vec<usize>,
    /// The largest pass's reach
    pub(super) reach: u32,
    /// One pass per stack, run one after another in the same working space
    pub(super) passes: Vec<WholePass>,
}
