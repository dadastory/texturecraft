use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use texturecraft_engine::compose::ImageRes;
use texturecraft_render::{Renderer, renderer::PreparedEnvironment, wgpu};

type Request = (String, Option<Arc<ImageRes>>);

/// One worker per viewport device. Rapid switches replace the queued request.
#[derive(Default)]
pub(super) struct EnvironmentJob {
    active: Option<(Arc<AtomicBool>, mpsc::Receiver<Option<PreparedEnvironment>>)>,
    pending: Option<Request>,
}

impl Drop for EnvironmentJob {
    fn drop(&mut self) {
        if let Some((cancel, _)) = &self.active {
            cancel.store(true, Ordering::Release);
        }
    }
}

impl EnvironmentJob {
    pub(super) fn update(&mut self, renderer: &mut Renderer, device: &wgpu::Device, queue: &wgpu::Queue, ctx: &egui::Context, request: Option<Request>) {
        if let Some(request) = request {
            if let Some((cancel, _)) = &self.active {
                cancel.store(true, Ordering::Release);
            }
            self.pending = Some(request);
        }
        if let Some((cancel, receiver)) = &self.active {
            match receiver.try_recv() {
                Ok(Some(light)) if !cancel.load(Ordering::Acquire) => renderer.install_environment(light),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => log::warn!("Environment lighting worker stopped"),
                Ok(_) => {}
            }
            self.active = None;
        }
        let Some((name, image)) = self.pending.take() else { return };
        if image.is_none() && renderer.environment_is_current(&name) {
            return;
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, receive) = mpsc::sync_channel(1);
        let filter = renderer.environment_filter();
        let work = {
            let (device, queue, ctx) = (device.clone(), queue.clone(), ctx.clone());
            let (name, image, cancel) = (name.clone(), image.clone(), cancelled.clone());
            move || {
                let light =
                    filter.prepare(&device, &queue, &name, image.as_deref(), filter.prefer_compute(image.as_deref()), || cancel.load(Ordering::Acquire));
                let _ = send.send(light);
                ctx.request_repaint();
            }
        };
        match std::thread::Builder::new().name("tc-environment".into()).spawn(work) {
            Ok(_) => self.active = Some((cancelled, receive)),
            Err(error) => {
                log::warn!("Preparing lighting on the viewport thread: {error}");
                renderer.set_environment(device, queue, &name, image.as_deref());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use texturecraft_render::headless::Headless;

    #[test]
    fn reselecting_the_visible_light_discards_an_in_flight_change() {
        let Some(mut h) = Headless::for_required_tests() else { return };
        let mut jobs = EnvironmentJob::default();
        let ctx = egui::Context::default();
        jobs.update(&mut h.renderer, &h.device, &h.queue, &ctx, Some(("Sunset".into(), None)));
        jobs.update(&mut h.renderer, &h.device, &h.queue, &ctx, Some(("Studio Soft".into(), None)));
        let settle = |jobs: &mut EnvironmentJob, h: &mut Headless| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while jobs.active.is_some() || jobs.pending.is_some() {
                assert!(Instant::now() < deadline, "lighting worker failed to deliver");
                std::thread::yield_now();
                jobs.update(&mut h.renderer, &h.device, &h.queue, &ctx, None);
            }
        };
        settle(&mut jobs, &mut h);
        assert!(h.renderer.environment_is_current("Studio Soft"));
        jobs.update(&mut h.renderer, &h.device, &h.queue, &ctx, Some(("Sunset".into(), None)));
        settle(&mut jobs, &mut h);
        assert!(h.renderer.environment_is_current("Sunset"));
    }
}
