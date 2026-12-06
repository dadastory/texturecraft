use super::{Duration, Instant};

#[derive(Default)]
pub(super) struct RetryBackoff {
    delay: Duration,
    pub(super) deadline: Option<Instant>,
}

impl RetryBackoff {
    pub(super) fn failed(&mut self, now: Instant) {
        const MIN_RETRY_DELAY: Duration = Duration::from_millis(100);
        const MAX_RETRY_DELAY: Duration = Duration::from_secs(2);

        // Keep the retry delayed even when an interaction wakes the UI
        self.delay = (self.delay * 2).clamp(MIN_RETRY_DELAY, MAX_RETRY_DELAY);
        self.deadline = Some(now + self.delay);
    }

    pub(super) fn remaining(&self, now: Instant) -> Duration {
        self.deadline.map_or(Duration::ZERO, |deadline| deadline.saturating_duration_since(now))
    }
}
