use super::*;

pub(super) struct Prepared {
    pub(super) program: Arc<CompositeProgram>,
    pub(super) occupied: Arc<BTreeSet<Page>>,
    pub(super) pages: BTreeSet<Page>,
    pub(super) completed: Vec<Page>,
    pub(super) watch: Option<MaterialCacheJob>,
    pub(super) extent: Extent,
    pub(super) shift: u32,
}

impl Prepared {
    pub(super) fn evicted(&self) -> bool {
        self.watch.as_ref().is_some_and(|job| matches!(job.state(), MaterialCacheState::Retry))
    }
}
