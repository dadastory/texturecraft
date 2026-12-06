use super::{Arc, AtomicU8, BTreeSet, CompositeRegion, MaterialCacheState, Ordering};

/// A request for a rectangle of viewport pages of the committed lower material.
#[derive(Clone, Debug)]
pub struct MaterialCacheJob {
    pub(crate) region: CompositeRegion,
    pub(super) state: Arc<AtomicU8>,
    pub(in super::super) occupied: Option<Arc<BTreeSet<(u32, u32)>>>,
}

impl MaterialCacheJob {
    pub fn new(region: CompositeRegion) -> Self {
        Self { region, state: Arc::default(), occupied: None }
    }

    /// Atlas pages the surface or its padding can sample. Empty gaps in a dirty
    /// rectangle need no cached lower material.
    pub fn with_occupied_pages(mut self, occupied: Arc<BTreeSet<(u32, u32)>>) -> Self {
        self.occupied = Some(occupied);
        self
    }

    pub fn state(&self) -> MaterialCacheState {
        match self.state.load(Ordering::Acquire) {
            1 => MaterialCacheState::Ready,
            2 => MaterialCacheState::Refused,
            3 => MaterialCacheState::Retry,
            _ => MaterialCacheState::Pending,
        }
    }

    pub(crate) fn set(&self, state: MaterialCacheState) {
        self.state.store(state as u8, Ordering::Release);
    }
}
