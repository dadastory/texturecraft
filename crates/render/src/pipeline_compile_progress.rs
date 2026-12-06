/// A snapshot of the current round of compositor pipeline compiles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PipelineCompileProgress {
    pub round_id: u64,
    pub done: usize,
    pub total: usize,
}
