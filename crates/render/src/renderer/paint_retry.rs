use std::sync::Arc;

use crate::gpu_composite::CompositeProgram;

/// One GPU allocation retry, including the frames spent restoring its surface.
pub(super) struct PaintRetry {
    pub(super) error: String,
    pub(super) word_limit: Option<usize>,
    submission: Arc<()>,
}

impl PaintRetry {
    pub(super) fn after_oom<T>(result: &Result<Result<T, String>, String>, program: &CompositeProgram, largest_words: usize) -> Option<Self> {
        let error = match result {
            Err(error) | Ok(Err(error)) if crate::gpu_memory::is_out_of_memory(error) => error.clone(),
            _ => return None,
        };
        Some(Self { error, word_limit: (largest_words > 1).then_some(largest_words / 2), submission: program.retry_identity.get_or_init(Arc::default).clone() })
    }

    pub(super) fn matches(&self, program: &CompositeProgram) -> bool {
        program.retry_identity.get().is_some_and(|current| Arc::ptr_eq(current, &self.submission))
    }
}
