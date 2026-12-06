use super::{Arc, AtomicBool, HistogramSchedule, Ordering, PanelHistogram, mpsc};

pub(super) struct HistogramJob {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) result: mpsc::Receiver<Result<Option<PanelHistogram>, String>>,
    #[cfg(target_arch = "wasm32")]
    _schedule: HistogramSchedule,
}

impl HistogramJob {
    pub(super) fn new(cancel: Arc<AtomicBool>, result: mpsc::Receiver<Result<Option<PanelHistogram>, String>>, schedule: HistogramSchedule) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let () = schedule;

        Self {
            cancel,
            result,
            #[cfg(target_arch = "wasm32")]
            _schedule: schedule,
        }
    }
}

impl Drop for HistogramJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
