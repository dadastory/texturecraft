use super::{RetryBackoff, WarmProgram, WarmScope};

pub(super) struct Preparation {
    pub(super) scope: WarmScope,
    pub(super) memory_budget_mb: u32,
    pub(super) program: WarmProgram,
    pub(super) refused: bool,
    pub(super) retry: RetryBackoff,
    pub(super) batch_limits: [u32; 2],
}
