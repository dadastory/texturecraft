use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use texturecraft_engine::compose::{DisplayKind, ThumbImage, ThumbOutput};
use texturecraft_engine::composite_device::{CompositeDevice, CompositeJob};
use texturecraft_engine::gpu_failure::GpuFailure;
use texturecraft_render::gpu_memory::GpuMemoryBudget;
use texturecraft_render::gpu_preview::{PreparedPreview, PreviewCompositor, PreviewFailure, PreviewInputs, PreviewResult, run_until_ready};

use super::{egui_wgpu, wgpu};
use crate::user_activity::UserActivity;

/// The viewport's device compositing shelf and orb previews, layer thumbnails and the material
/// overview with a renderer of their own. Each preview compiles its program before taking the
/// compositor, and the compositor compiles new pipelines on worker threads: a worker holds the
/// lock only while it composites.
pub(super) struct PreviewCompositeDevice {
    pub(super) render_state: egui_wgpu::RenderState,
    pub(super) compositor: Mutex<PreviewCompositor>,
    /// The GPU memory budget setting in megabytes (0: automatic), which caps the preview
    /// renderer's cached inputs as it caps the viewport's
    memory_budget_mb: Arc<AtomicU32>,
    /// Each try starts only while the user is idle
    activity: Arc<UserActivity>,
}

impl PreviewCompositeDevice {
    pub(super) fn new(
        render_state: egui_wgpu::RenderState,
        memory_budget_mb: Arc<AtomicU32>,
        compositor: PreviewCompositor,
        activity: Arc<UserActivity>,
    ) -> PreviewCompositeDevice {
        PreviewCompositeDevice { render_state, compositor: Mutex::new(compositor), memory_budget_mb, activity }
    }

    /// Apply the current budget setting before a preview composites
    fn follow_budget(&self) {
        let budget = GpuMemoryBudget::from_megabytes(self.memory_budget_mb.load(Ordering::Relaxed));
        self.compositor.lock().unwrap_or_else(PoisonError::into_inner).set_memory_budget(budget);
    }
}

impl CompositeDevice for PreviewCompositeDevice {
    fn histogram(&self, job: &CompositeJob, output: ThumbOutput) -> Result<texturecraft_engine::compose::EffectHistogram, GpuFailure> {
        self.follow_budget();
        let prepared = PreparedPreview::histogram(&inputs(job), output).map_err(failure)?;
        match run((&self.compositor, &self.activity), (&self.render_state.device, &self.render_state.queue), job, &prepared)? {
            PreviewResult::Histogram(counts) => Ok(counts),
            _ => Err(GpuFailure::Refused("the preview is not a histogram".into())),
        }
    }

    fn display_maps(&self, job: &CompositeJob, kinds: &[DisplayKind]) -> Result<texturecraft_engine::composite_device::DisplayMaps, GpuFailure> {
        self.follow_budget();
        display_maps((&self.compositor, &self.activity), (&self.render_state.device, &self.render_state.queue), job, kinds)
    }

    fn thumbnail(&self, job: &CompositeJob, output: ThumbOutput) -> Result<ThumbImage, GpuFailure> {
        self.follow_budget();
        thumbnail((&self.compositor, &self.activity), (&self.render_state.device, &self.render_state.queue), job, output)
    }
}

fn inputs<'a>(job: &CompositeJob<'a>) -> PreviewInputs<'a> {
    let CompositeJob { project, ts, pixels, mesh, gbuf, baked, images, shift, padding, cancel: _ } = *job;
    PreviewInputs { project, ts, pixels, mesh, gbuf, baked, images, shift, padding }
}

fn failure(failure: PreviewFailure) -> GpuFailure {
    match failure {
        PreviewFailure::Refused(reason) => GpuFailure::Refused(reason),
        PreviewFailure::Device(error) => GpuFailure::Device(error),
        PreviewFailure::Cancelled => GpuFailure::Device("the preview was cancelled".into()),
    }
}

/// The compositor previews run on and the flag each try waits for
type PreviewTarget<'a> = (&'a Mutex<PreviewCompositor>, &'a UserActivity);

/// Run `prepared` on `compositor`, locking it only for each composite, until `job` is cancelled
fn run(
    (compositor, activity): PreviewTarget,
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    job: &CompositeJob,
    prepared: &PreparedPreview,
) -> Result<PreviewResult, GpuFailure> {
    let composite = |prepared: &PreparedPreview| compositor.lock().unwrap_or_else(PoisonError::into_inner).run(device, queue, prepared);
    run_when_idle(activity, job.cancel, prepared, composite).map_err(failure)
}

/// [`run_until_ready`], starting each try (compile, upload, render or readback) only while the
/// user is idle. A try already running finishes.
pub(super) fn run_when_idle(
    activity: &UserActivity,
    cancel: Option<&AtomicBool>,
    prepared: &PreparedPreview,
    mut run: impl FnMut(&PreparedPreview) -> Result<Option<PreviewResult>, PreviewFailure>,
) -> Result<PreviewResult, PreviewFailure> {
    run_until_ready(prepared, cancel, |prepared| {
        if !activity.wait_until_idle(cancel) {
            return Err(PreviewFailure::Cancelled);
        }

        run(prepared)
    })
}

/// [`CompositeDevice::display_maps`] on `compositor`
pub(super) fn display_maps(
    target: PreviewTarget,
    gpu: (&wgpu::Device, &wgpu::Queue),
    job: &CompositeJob,
    kinds: &[DisplayKind],
) -> Result<texturecraft_engine::composite_device::DisplayMaps, GpuFailure> {
    let prepared = PreparedPreview::maps(&inputs(job), kinds).map_err(failure)?;
    match run(target, gpu, job, &prepared)? {
        PreviewResult::Maps(maps) => Ok(maps),
        _ => Err(GpuFailure::Refused("the preview is not display maps".into())),
    }
}

/// [`CompositeDevice::thumbnail`] on `compositor`
pub(super) fn thumbnail(target: PreviewTarget, gpu: (&wgpu::Device, &wgpu::Queue), job: &CompositeJob, output: ThumbOutput) -> Result<ThumbImage, GpuFailure> {
    let prepared = PreparedPreview::thumbnail(&inputs(job), output).map_err(failure)?;
    match run(target, gpu, job, &prepared)? {
        PreviewResult::Thumbnail(width, height, rgba) => Ok(ThumbImage { width, height, rgba }),
        _ => Err(GpuFailure::Refused("the preview is not a thumbnail".into())),
    }
}
