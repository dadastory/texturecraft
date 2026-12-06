use super::{CompileQueue, Priority};
use std::sync::{Arc, PoisonError, Weak};

/// A queued compile can be claimed exactly once, by a worker or by its caller.
#[derive(Default)]
pub(crate) struct Ticket {
    pub(super) queue: Weak<CompileQueue>,
    pub(super) id: u64,
    pub(super) priority: Priority,
    pub(super) observers: Option<Arc<super::compile_observers::CompileObservers>>,
}

impl Ticket {
    pub(crate) fn observe(&self, owner: &Arc<crate::PipelineCompiles>) {
        if let Some(observers) = &self.observers {
            observers.observe(owner);
        }
    }

    pub(crate) fn promote_to(&mut self, priority: Priority) {
        if priority <= self.priority {
            return;
        }

        let Some(queue) = self.queue.upgrade() else { return };
        let mut pending = queue.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(position) = pending.jobs(self.priority).iter().position(|(id, _)| *id == self.id) else { return };

        // Keep the job runnable in its original lane if a dedicated worker cannot start
        if priority == Priority::Interactive && queue.start_worker(&mut pending, priority).is_err() {
            return;
        }

        if let Some(job) = pending.jobs(self.priority).remove(position) {
            pending.jobs(priority).push_back(job);
            self.priority = priority;
        }
    }

    /// Claim a still-queued job on this thread. A running job publishes its result normally.
    pub(crate) fn run_now(&mut self) {
        let Some(queue) = self.queue.upgrade() else { return };
        let job = {
            let mut pending = queue.0.lock().unwrap_or_else(PoisonError::into_inner);
            let jobs = pending.jobs(self.priority);
            jobs.iter().position(|(id, _)| *id == self.id).and_then(|position| jobs.remove(position))
        };

        self.queue = Weak::new();
        if let Some((_, job)) = job {
            job();
        }
    }
}
