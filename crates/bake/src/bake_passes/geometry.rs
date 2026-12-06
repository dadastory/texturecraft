use super::BakeWindow;
use crate::cage::RayFrame;
use crate::map::{BakeContext, Source};
use crate::tracing::{CpuTracer, RayScene, Tracer};
use crate::{BakeError, BakeOutput, BakeRequest, MeshExtent, Progress};

/// Immutable geometry shared by every map of a streamed bake.
pub(super) struct Geometry<'a> {
    extent: MeshExtent,
    frame: RayFrame<'a>,
    sources: (Source<'a>, Option<Source<'a>>),
}

impl<'a> Geometry<'a> {
    pub(super) fn new(request: &BakeRequest<'a>) -> Result<Self, BakeError> {
        let extent = MeshExtent::of(request.mesh)?;
        let frame = RayFrame::new(request, extent)?;
        Ok(Self { extent, frame, sources: Source::of_request(request) })
    }
}

impl Geometry<'_> {
    pub(super) fn bake<'work>(
        &'work self,
        request: &BakeRequest,
        progress: &'work Progress,
        window: BakeWindow,
        tracer: Option<&'work dyn Tracer>,
        scene: &mut Option<Box<dyn RayScene + 'work>>,
    ) -> Result<BakeOutput, BakeError> {
        let context = BakeContext::with_frame(request, self.extent, &self.frame, &self.sources);
        let meshes = || std::iter::once(&self.sources.0).chain(&self.sources.1).map(Source::trace).collect::<Vec<_>>();
        let bake = |scene: &mut dyn RayScene, name| crate::bake_prepared(request, &context, progress, window, scene, name);
        let cpu = || bake(CpuTracer.scene(&meshes())?.as_mut(), CpuTracer.name());
        let Some(tracer) = tracer.filter(|_| context.casts_rays()) else { return cpu() };
        let result = (|| {
            let scene = match scene {
                Some(scene) => scene,
                None => scene.insert(tracer.scene_for_bake(&meshes(), progress)?),
            };
            bake(scene.as_mut(), tracer.name())
        })();
        if let Err(BakeError::Tracer(error)) = result {
            *scene = None;
            let mut output = cpu()?;
            output.tracer = format!("CPU ({} unavailable: {error})", tracer.name());
            Ok(output)
        } else {
            result
        }
    }
}
