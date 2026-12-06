//! Settings › Resources › Undo history steps: how many undo steps a session keeps

use std::sync::atomic::{AtomicU32, Ordering};

/// Undo steps kept by default
pub const DEFAULT_HISTORY_STEPS: u32 = 200;

static HISTORY_STEPS: AtomicU32 = AtomicU32::new(DEFAULT_HISTORY_STEPS);

/// Keep `steps` undo steps, dropping the oldest beyond them at the next step; 0 keeps every step
pub fn set_history_steps(steps: u32) {
    HISTORY_STEPS.store(steps, Ordering::Relaxed);
}

/// The undo steps kept (0: every step)
pub fn history_steps() -> u32 {
    HISTORY_STEPS.load(Ordering::Relaxed)
}

/// The oldest steps to drop from a history of `len` steps
pub(crate) fn excess_steps(len: usize) -> usize {
    excess(len, history_steps())
}

fn excess(len: usize, steps: u32) -> usize {
    if steps == 0 {
        return 0;
    }

    len.saturating_sub(steps as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_steps_keep_the_whole_history_and_others_drop_the_oldest() {
        assert_eq!(excess(100_000, 0), 0, "0 keeps every step");
        assert_eq!(excess(250, 200), 50);
        assert_eq!(excess(10, 200), 0);
    }
}
