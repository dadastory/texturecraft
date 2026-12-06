use std::sync::{Arc, Mutex, PoisonError};

use super::file_work_threads;

/// A thread pool of [`file_work_threads`] threads that follows Cores kept for the UI: it is built
/// again when the setting changes, so applied settings take effect at the next job
pub struct FileWorkPool {
    name: &'static str,
    built: Mutex<Option<(usize, Arc<rayon::ThreadPool>)>>,
}

impl FileWorkPool {
    /// A pool whose threads are named `name-<index>`, built at its first use
    pub const fn new(name: &'static str) -> FileWorkPool {
        FileWorkPool { name, built: Mutex::new(None) }
    }

    /// The pool at today's [`file_work_threads`]; None where no pool can start
    pub fn get(&self) -> Option<Arc<rayon::ThreadPool>> {
        self.sized(file_work_threads())
    }

    pub(super) fn sized(&self, threads: usize) -> Option<Arc<rayon::ThreadPool>> {
        let mut slot = self.built.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((built_threads, pool)) = slot.as_ref()
            && *built_threads == threads
        {
            return Some(pool.clone());
        }

        let name = self.name;
        let built = rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(move |index| format!("{name}-{index}")).build();
        let pool = Arc::new(built.ok()?);
        *slot = Some((threads, pool.clone()));
        Some(pool)
    }
}
