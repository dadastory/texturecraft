use std::sync::atomic::{AtomicUsize, Ordering};

/// Padding maps being built on workers, whichever padding asked for them: a padding replaced
/// while its map builds (another UV padding mode, a resized set) leaves the worker running
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// One running padding map worker, counted until it finishes, fails or is dropped unrun
pub(crate) struct WorkerAdmission;

impl WorkerAdmission {
    pub(crate) fn admit() -> Self {
        RUNNING.fetch_add(1, Ordering::AcqRel);
        Self
    }

    /// Whether any padding map is being built on a worker
    pub(crate) fn any_running() -> bool {
        RUNNING.load(Ordering::Acquire) > 0
    }
}

impl Drop for WorkerAdmission {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}
