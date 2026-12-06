use super::{Arc, CameraKey, OnceLock, Pages};

#[derive(Clone, Default)]
pub(super) struct CameraPriority {
    pub(super) ready: Option<(CameraKey, Pages)>,
    pub(super) running: Option<(CameraKey, Arc<OnceLock<Pages>>)>,
}
