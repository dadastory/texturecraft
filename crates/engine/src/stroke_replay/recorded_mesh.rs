use std::sync::{Arc, OnceLock, Weak};

use texturecraft_geom::Mesh;

use super::mesh_fingerprint;

/// Journal identity is cheap while painting. A fingerprint is needed only for the archive.
#[derive(Clone, Debug)]
pub(super) struct RecordedMesh {
    mesh: Weak<Mesh>,
    fingerprint: Arc<OnceLock<u64>>,
}

impl RecordedMesh {
    pub(super) fn new(mesh: &Arc<Mesh>) -> Self {
        Self { mesh: Arc::downgrade(mesh), fingerprint: Arc::default() }
    }

    pub(super) fn matches(&self, mesh: &Arc<Mesh>) -> bool {
        std::ptr::eq(self.mesh.as_ptr(), Arc::as_ptr(mesh))
    }

    pub(super) fn fingerprint(&self, mesh: &Mesh) -> u64 {
        *self.fingerprint.get_or_init(|| mesh_fingerprint(mesh))
    }
}
