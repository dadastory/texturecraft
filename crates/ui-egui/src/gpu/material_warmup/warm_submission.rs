use super::{Arc, AtomicBool, AtomicU8, CompositeProgram, MaterialCacheJob, MaterialCacheState, Ordering, QUEUED, SUBMITTED, wgpu};

pub(in super::super) struct WarmSubmission {
    pub(in super::super) ts: usize,
    pub(in super::super) program: Arc<CompositeProgram>,
    pub(in super::super) job: MaterialCacheJob,
    pub(super) dispatch: Arc<AtomicU8>,
    pub(super) gpu_busy: Arc<AtomicBool>,
}

impl WarmSubmission {
    /// Reserve the slot before the renderer can publish a ready job. The slot is shared
    /// across material selections because retiring a job cannot cancel queued GPU work.
    pub(in super::super) fn begin(&self) -> bool {
        if self.gpu_busy.swap(true, Ordering::AcqRel) {
            return false;
        }

        let current = self.dispatch.compare_exchange(QUEUED, SUBMITTED, Ordering::AcqRel, Ordering::Acquire).is_ok();
        if !current {
            self.gpu_busy.store(false, Ordering::Release);
        }
        current
    }

    /// Let the next cache block wait for the queue without blocking foreground painting.
    pub(in super::super) fn submitted(&self, queue: &wgpu::Queue, ctx: Option<&egui::Context>) {
        if !matches!(self.job.state(), MaterialCacheState::Pending) {
            let (busy, ctx) = (self.gpu_busy.clone(), ctx.cloned());
            queue.on_submitted_work_done(move || {
                busy.store(false, Ordering::Release);
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            });
        } else {
            self.gpu_busy.store(false, Ordering::Release);
        }
    }
}
