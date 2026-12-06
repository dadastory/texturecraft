use super::*;

pub(super) struct InFlight {
    pub(super) scope: WarmScope,
    pub(super) program: Arc<CompositeProgram>,
    pub(super) block: PageBlock,
    pub(super) job: MaterialCacheJob,
    pub(super) dispatch: Arc<AtomicU8>,
    pub(super) started: Instant,
}

impl InFlight {
    pub(super) fn submission(&self, gpu_busy: &Arc<AtomicBool>) -> WarmSubmission {
        WarmSubmission { ts: self.scope.ts, program: self.program.clone(), job: self.job.clone(), dispatch: self.dispatch.clone(), gpu_busy: gpu_busy.clone() }
    }

    pub(super) fn retire(&self) {
        self.dispatch.store(RETIRED, Ordering::Release);
    }
}
