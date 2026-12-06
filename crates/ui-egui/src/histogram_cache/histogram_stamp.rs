use super::{HistogramRequest, Session};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct HistogramStamp {
    project: u64,
    mesh: u64,
    revision: u64,
    pub(super) request: HistogramRequest,
    solo: Option<texturecraft_engine::Solo>,
}

impl HistogramStamp {
    pub(super) fn new(session: &Session, request: HistogramRequest) -> Self {
        Self { project: session.project_id, mesh: session.mesh_id, revision: session.revision, request, solo: session.solo }
    }

    pub(super) fn same_target(self, other: Self) -> bool {
        Self { revision: other.revision, ..self } == other
    }
}
