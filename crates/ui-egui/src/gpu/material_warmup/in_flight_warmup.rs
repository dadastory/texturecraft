use super::{Arc, AtomicBool, AtomicU8, CompositeProgram, Instant, MaterialCacheJob, Ordering, PageBlock, RETIRED, WarmScope, WarmSubmission};

pub(super) struct InFlightWarmup {
    pub(super) scope: WarmScope,
    pub(super) program: Arc<CompositeProgram>,
    pub(super) block: PageBlock,
    pub(super) job: MaterialCacheJob,
    pub(super) dispatch: Arc<AtomicU8>,
    pub(super) started: Instant,
}

impl InFlightWarmup {
    pub(super) fn submission(&self, gpu_busy: &Arc<AtomicBool>) -> WarmSubmission {
        WarmSubmission { ts: self.scope.ts, program: self.program.clone(), job: self.job.clone(), dispatch: self.dispatch.clone(), gpu_busy: gpu_busy.clone() }
    }

    pub(super) fn retire(&self) {
        self.dispatch.store(RETIRED, Ordering::Release);
    }
}
