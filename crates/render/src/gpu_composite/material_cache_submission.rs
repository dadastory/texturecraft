use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::MaterialCacheAccounting;

/// Tracks the charge until either the queue completes the work or it drops the callback.
pub(super) struct MaterialCacheSubmission<Charge> {
    accounting: Arc<MaterialCacheAccounting>,
    charge: Option<Charge>,
}

impl<Charge> MaterialCacheSubmission<Charge> {
    pub(super) fn new(accounting: Arc<MaterialCacheAccounting>, charge: Charge) -> Self {
        accounting.pending_submissions.fetch_add(1, Ordering::Relaxed);
        Self { accounting, charge: Some(charge) }
    }
}

impl<Charge> Drop for MaterialCacheSubmission<Charge> {
    fn drop(&mut self) {
        // Publish released bytes before marking the submission retired
        drop(self.charge.take());
        self.accounting.pending_submissions.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_submissions_without_running_the_queue_callbacks_releases_distinct_charges() {
        let accounting = Arc::new(MaterialCacheAccounting::default());
        let first = Arc::new(());
        let second = Arc::new(());
        let first_charge = Arc::downgrade(&first);
        let second_charge = Arc::downgrade(&second);
        let first = MaterialCacheSubmission::new(accounting.clone(), first);
        let second = MaterialCacheSubmission::new(accounting.clone(), second);

        drop(first);

        assert!(first_charge.upgrade().is_none());
        assert!(second_charge.upgrade().is_some());
        assert!(accounting.has_pending_submissions());

        drop(second);

        assert!(second_charge.upgrade().is_none());
        assert!(!accounting.has_pending_submissions());
        assert_eq!(Arc::strong_count(&accounting), 1);
        eprintln!(
            "2 distinct queued charges released independently. Counter payload: {} -> {} bytes per renderer, excluding the shared Arc header",
            size_of::<std::sync::atomic::AtomicU64>(),
            size_of_val(&*accounting)
        );
    }
}
