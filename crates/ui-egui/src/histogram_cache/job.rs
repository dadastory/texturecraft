use super::*;

pub(super) struct Job {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) result: mpsc::Receiver<Result<Option<PanelHistogram>, String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
