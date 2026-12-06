//! Opaque stroke replay payload. The engine owns its schema.

use std::{borrow::Cow, fmt, sync::Arc};

use crate::Result;

use super::stroke_replay_source::StrokeReplaySource;

/// Stored stroke operations, or an immutable snapshot encoded by the save worker.
#[derive(Clone)]
pub struct StrokeReplayData(StrokeReplaySource);

impl StrokeReplayData {
    pub(super) fn loaded(bytes: Vec<u8>) -> Self {
        Self(StrokeReplaySource::Loaded(Arc::new(bytes)))
    }

    pub fn snapshot(encode: impl Fn() -> Result<Vec<u8>> + Send + Sync + 'static) -> Self {
        Self(StrokeReplaySource::Snapshot(Arc::new(encode)))
    }

    pub fn bytes(&self) -> Result<Cow<'_, [u8]>> {
        match &self.0 {
            StrokeReplaySource::Loaded(bytes) => Ok(Cow::Borrowed(bytes.as_slice())),
            StrokeReplaySource::Snapshot(encode) => encode().map(Cow::Owned),
        }
    }
}

impl fmt::Debug for StrokeReplayData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            StrokeReplaySource::Loaded(bytes) => formatter.debug_struct("StrokeReplayData").field("bytes", &bytes.len()).finish(),
            StrokeReplaySource::Snapshot(_) => formatter.debug_struct("StrokeReplayData").finish_non_exhaustive(),
        }
    }
}
