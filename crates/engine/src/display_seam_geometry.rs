use std::sync::Arc;

use texturecraft_geom::{Mesh, UvSeam};

/// Seam topology shared with the worker that prepares display padding.
pub(crate) struct DisplaySeamGeometry {
    pub(crate) mesh: Arc<Mesh>,
    pub(crate) material: usize,
    pub(crate) seams: Vec<UvSeam>,
}

impl DisplaySeamGeometry {
    pub(crate) fn new(mesh: &Arc<Mesh>, material: usize) -> Option<Self> {
        let seams = UvSeam::of_material(mesh, material);
        (!seams.is_empty()).then(|| Self { mesh: mesh.clone(), material, seams })
    }
}
