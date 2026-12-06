use super::{Arc, AtomicUsize, Ordering};

/// Counts a frame's queued composite until submission completes or the frame is dropped.
pub(super) struct CompositeWork {
    pub(super) in_flight: Arc<AtomicUsize>,
    pub(super) started: Option<f64>,
}

impl Drop for CompositeWork {
    fn drop(&mut self) {
        self.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}
