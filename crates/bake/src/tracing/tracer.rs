use super::{RayScene, TraceMesh};
use crate::{BakeError, Progress};

pub trait Tracer: Send + Sync {
    fn name(&self) -> String;

    fn scene<'a>(&'a self, meshes: &[TraceMesh<'a>]) -> Result<Box<dyn RayScene + 'a>, BakeError>;

    /// A bake supplies cancellation to backends that split a single call into multiple submissions.
    fn scene_for_bake<'a>(&'a self, meshes: &[TraceMesh<'a>], _progress: &'a Progress) -> Result<Box<dyn RayScene + 'a>, BakeError> {
        self.scene(meshes)
    }
}
