use std::sync::Arc;

use crate::Result;

type Encode = dyn Fn() -> Result<Vec<u8>> + Send + Sync;

#[derive(Clone)]
pub(super) enum StrokeReplaySource {
    Loaded(Arc<Vec<u8>>),
    Snapshot(Arc<Encode>),
}
