use crate::BakeError;
use crate::tracing::{CpuTracer, RayScene, TraceMesh, Tracer};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct SceneCountingTracer {
    scenes: AtomicUsize,
}

impl SceneCountingTracer {
    pub(super) fn scenes(&self) -> usize {
        self.scenes.load(Ordering::Relaxed)
    }
}

impl Tracer for SceneCountingTracer {
    fn name(&self) -> String {
        "counted".into()
    }

    fn scene<'a>(&'a self, meshes: &[TraceMesh<'a>]) -> Result<Box<dyn RayScene + 'a>, BakeError> {
        self.scenes.fetch_add(1, Ordering::Relaxed);
        CpuTracer.scene(meshes)
    }
}
