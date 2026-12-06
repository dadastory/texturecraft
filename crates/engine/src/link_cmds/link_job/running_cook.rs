use super::{APP_CLOSING, AtomicBool, COOK_CANCELED, RUNNING_COOKS, Result, io};

/// Counts one cook process as running until it is dropped
pub(super) struct RunningCook;

impl RunningCook {
    /// Count a cook as running, or refuse it once the app is closing
    pub(super) fn start() -> Result<RunningCook> {
        Self::start_unless(&APP_CLOSING)
    }

    /// [`Self::start`] with the closing flag given: checked under the count's lock, so a cook that
    /// starts while [`super::stop_running_cooks`] waits is counted, and one that starts after is refused
    pub(super) fn start_unless(closing: &AtomicBool) -> Result<RunningCook> {
        let mut running = RUNNING_COOKS.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if closing.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(io(COOK_CANCELED));
        }

        *running += 1;
        Ok(RunningCook)
    }
}

impl Drop for RunningCook {
    fn drop(&mut self) {
        let (count, done) = &RUNNING_COOKS;
        let mut running = count.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *running = running.saturating_sub(1);
        done.notify_all();
    }
}
