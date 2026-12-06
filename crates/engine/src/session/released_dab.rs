use super::{Arc, AtomicBool, Ordering};

/// A released dab keeps priority until its display upload is sent.
#[derive(Clone)]
pub struct ReleasedDab {
    pub(super) tile: (u32, u32),
    pub(super) uploaded: Arc<AtomicBool>,
}

impl ReleasedDab {
    pub(crate) fn new(tile: (u32, u32)) -> Self {
        Self { tile, uploaded: Arc::default() }
    }

    pub(crate) fn pending_tile(&self) -> Option<(u32, u32)> {
        (!self.uploaded.load(Ordering::Acquire)).then_some(self.tile)
    }

    pub fn acknowledge_upload(&self) {
        self.uploaded.store(true, Ordering::Release);
    }
}
