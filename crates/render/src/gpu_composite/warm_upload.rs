use std::sync::{Arc, Mutex, PoisonError, Weak, mpsc};

use super::{GPU_PIPELINES_PENDING, uploaded_input::UploadedInput};
use crate::gpu_memory::upload_budget::{UploadBudget, settle};

mod warm_slot;
pub(super) use warm_slot::WarmSlot;

type UploadResult = Result<(UploadedInput, Arc<UploadBudget>), String>;

/// Only one worker owns staging memory, including while its cancelled GPU submissions retire.
pub(super) struct WarmUpload {
    budget: Weak<UploadBudget>,
    worker: std::thread::JoinHandle<()>,
    result: Mutex<Option<mpsc::Receiver<UploadResult>>>,
}

impl WarmUpload {
    pub(super) fn start(
        slot: &Arc<WarmSlot>,
        queue: &wgpu::Queue,
        available: u64,
        resident_headroom: u64,
        upload: impl FnOnce(&wgpu::Device, &wgpu::Queue, &UploadBudget) -> Result<UploadedInput, String> + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let (control, lease) = slot.reserve(available, resident_headroom)?;
        let budget = Arc::downgrade(&control);
        let (slot, queue) = (slot.clone(), queue.clone());
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("material-input-upload".into())
            .spawn(move || {
                let device = &slot.device;
                let result = crate::gpu_trace::scoped(device, "background material input", || {
                    let input = upload(device, &queue, &control);

                    // Even cancellation or a partial final window can leave writes on the queue
                    settle(device, &queue)?;
                    input
                })
                .and_then(|input| input);
                let _ = sender.send(result.map(|input| (input, control)));
                drop(lease);
                wake();
            })
            .map_err(|error| error.to_string())?;

        Ok(Self { budget, worker, result: Mutex::new(Some(receiver)) })
    }

    pub(super) fn cancel(&mut self) {
        if let Some(budget) = self.budget.upgrade() {
            budget.cancel();
        }

        // Drop a finished texture now, even if the user never requests another warm frame
        self.result.get_mut().unwrap_or_else(PoisonError::into_inner).take();
    }

    pub(super) fn poll(&mut self) -> Result<Option<UploadedInput>, String> {
        let Some(receiver) = self.result.get_mut().unwrap_or_else(PoisonError::into_inner) else {
            // Keep the worker's slot until its final fence retires the cancelled writes
            return if self.worker.is_finished() { Ok(None) } else { Err(GPU_PIPELINES_PENDING.into()) };
        };

        match receiver.try_recv() {
            Ok(result) => result.map(|(input, _budget)| Some(input)),
            Err(mpsc::TryRecvError::Empty) => Err(GPU_PIPELINES_PENDING.into()),
            Err(mpsc::TryRecvError::Disconnected) => Err("Background material upload stopped.".into()),
        }
    }
}

impl Drop for WarmUpload {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_composite::{IdBake, IdBakeCache, oracle};

    #[test]
    fn a_warm_upload_distinguishes_resident_headroom_from_retiring_reservations() {
        use crate::gpu_memory::upload_budget::MATERIAL_CACHE_BUDGET_BUSY;

        let Some(gpu) = crate::headless::Headless::for_required_tests() else { return };
        let slot = WarmSlot::for_device(&gpu.device);
        let (queued, worker) = slot.reserve(64, 64).unwrap();
        queued.reserve(32).unwrap();
        drop(worker);
        let (pending, worker) = slot.reserve(64, 64).unwrap();

        assert_eq!(slot.bytes(), 32);
        assert_ne!(pending.reserve(65).unwrap_err(), MATERIAL_CACHE_BUDGET_BUSY, "foreground occupancy blocks this input");
        assert_eq!(pending.reserve(64).unwrap_err(), MATERIAL_CACHE_BUDGET_BUSY, "the queued result can release its reservation");
        assert_eq!(slot.bytes(), 32, "refusals add no charge");

        drop((pending, worker, queued));
        let (retried, worker) = slot.reserve(64, 64).unwrap();
        retried.reserve(64).unwrap();

        assert_eq!(slot.bytes(), 64);
        drop((retried, worker));
        assert_eq!(slot.bytes(), 0);
        eprintln!("reservation bytes: 32 while queued, 32 after refusals, 64 on retry, 0 after release");
    }

    #[test]
    fn an_unclaimed_texture_counts_against_the_budget_without_blocking_a_second_upload() {
        let Some(gpu) = oracle::headless() else { return };
        let slot = WarmSlot::for_device(&gpu.device);
        let upload = |budget_bytes| {
            WarmUpload::start(
                &slot,
                &gpu.queue,
                budget_bytes,
                budget_bytes,
                |device, queue, budget| {
                    let input = IdBake { size: [2, 1], data: Arc::new(vec![1.0; 6]) };
                    Ok(UploadedInput::IdBake(0, IdBakeCache::upload(device, queue, &input, Some(budget), false)?))
                },
                || {},
            )
            .unwrap()
        };
        let wait = |upload: &WarmUpload| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !upload.worker.is_finished() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
        };

        let mut first = upload(64);
        wait(&first);
        let resident = slot.bytes();

        assert!(resident > 0 && !slot.busy());
        let mut over_budget = upload(2 * resident - 1);
        wait(&over_budget);

        assert!(matches!(over_budget.poll(), Err(reason) if reason.contains("budget")));

        let mut second = upload(2 * resident);
        wait(&second);

        assert_eq!(slot.bytes(), 2 * resident);
        assert!(matches!(second.poll(), Ok(Some(_))));
        assert_eq!(slot.bytes(), resident, "only the first result is still awaiting publication");
        first.cancel();

        assert_eq!(slot.bytes(), 0, "discarding the unclaimed texture releases its charge");
    }

    #[test]
    fn a_failed_compositor_reports_retiring_uploads_until_their_release() {
        use texturecraft_core::{Channel, Fill, Layer, LayerKind, Project, Source, TextureSet};

        let Some(mut gpu) = oracle::headless() else { return };
        let mut project = Project::new("Cache recovery", "builtin:plane");
        project.texture_sets.push(TextureSet::new("Plane", 0, 64));
        let fill = Fill { sources: [(Channel::BaseColor, Source::Uniform([0.6, 0.3, 0.2]))].into(), ..Default::default() };
        let layer = Layer::new(project.alloc_id(), "Fill", LayerKind::Fill(fill), &[Channel::BaseColor]);
        project.insert_layer(0, layer, None, false).unwrap();
        let program = crate::gpu_composite::CompositeProgram::try_compile_region(&project, &Default::default(), 0, None).unwrap();
        gpu.renderer.set_texture_sets(&gpu.device, &gpu.queue, &[((64, 64), 0)], 1);
        gpu.renderer.composite_on_gpu(&gpu.device, &gpu.queue, 0, &program).unwrap();
        let resident = gpu.renderer.sample_composite_input_bytes();
        let slot = WarmSlot::for_device(&gpu.device);
        let observed_slot = Arc::downgrade(&slot);
        let (completed, lease) = slot.reserve(64, 64).unwrap();
        completed.reserve(16).unwrap();
        assert_eq!(gpu.renderer.sample_composite_input_bytes(), resident + completed.bytes());

        drop((completed, lease));

        assert!(gpu.renderer.composite_inputs_changed(), "a released reservation invalidates the live compositor's sample");
        assert_eq!(gpu.renderer.sample_composite_input_bytes(), resident);

        let (budget, lease) = slot.reserve(64, 64).unwrap();
        budget.reserve(32).unwrap();
        budget.cancel();

        gpu.renderer.fail_next_gpu_attempts(2);
        let result = gpu.renderer.composite_on_gpu(&gpu.device, &gpu.queue, 0, &program);

        assert!(result.is_err_and(|reason| crate::gpu_memory::is_out_of_memory(&reason)));
        let reported = gpu.renderer.sample_composite_input_bytes();
        assert_eq!(reported, budget.bytes(), "a cancelled upload still holds its allocation");

        drop((budget, lease, slot));

        assert!(observed_slot.upgrade().is_none(), "reporting cannot hold the upload slot or its device");
        assert!(gpu.renderer.composite_inputs_changed());
        assert_eq!(gpu.renderer.sample_composite_input_bytes(), 0);
    }

    #[test]
    fn cancelled_upload_keeps_its_slot_and_never_publishes_the_old_texture() {
        let Some(gpu) = oracle::headless() else { return };
        let (ready, started) = mpsc::channel();
        let (resume, next) = mpsc::channel();
        let (wake, reported) = mpsc::channel();
        let slot = WarmSlot::for_device(&gpu.device);
        let mut upload = WarmUpload::start(
            &slot,
            &gpu.queue,
            64,
            64,
            move |device, queue, budget| {
                let input = IdBake { size: [2, 1], data: Arc::new(vec![1.0; 6]) };
                let cache = IdBakeCache::upload(device, queue, &input, Some(budget), false)?;
                ready.send(()).unwrap();
                next.recv().unwrap();
                Ok(UploadedInput::IdBake(0, cache))
            },
            move || wake.send(()).unwrap(),
        )
        .unwrap();
        started.recv_timeout(std::time::Duration::from_secs(30)).unwrap();

        assert_eq!(slot.bytes(), 32);

        upload.cancel();

        assert!(matches!(upload.poll(), Err(error) if error == GPU_PIPELINES_PENDING));
        assert_eq!(slot.bytes(), 32);
        drop(upload);
        drop(slot);
        let replacement = WarmSlot::for_device(&gpu.device);

        assert!(replacement.busy());
        assert_eq!(replacement.bytes(), 32);
        assert!(matches!(replacement.reserve(64, 64), Err(error) if error == GPU_PIPELINES_PENDING));
        assert_eq!(reported.try_recv(), Err(mpsc::TryRecvError::Empty));

        resume.send(()).unwrap();
        reported.recv_timeout(std::time::Duration::from_secs(30)).expect("retiring the cancelled upload wakes the viewport");

        assert!(!replacement.busy());
        assert_eq!(replacement.bytes(), 0);
        assert!(replacement.reserve(64, 64).is_ok());
    }

    /// A background upload larger than the pending limit retires its earlier bands by polling,
    /// never with a blocking device wait
    #[test]
    fn a_background_upload_over_the_pending_limit_never_blocks_the_device() {
        let Some(gpu) = oracle::headless() else { return };
        let (width, height) = (2048, 3000);
        let input = IdBake { size: [width, height], data: Arc::new(vec![0.5; (width * height * 3) as usize]) };
        let budget = UploadBudget::new(u64::MAX, u64::MAX);
        crate::gpu_composite::UPLOAD_WAITS.set(0);

        IdBakeCache::upload(&gpu.device, &gpu.queue, &input, Some(&budget), false).unwrap();
        settle(&gpu.device, &gpu.queue).unwrap();

        assert!(budget.bytes() > crate::gpu_memory::upload_budget::INPUT_PENDING_BYTES);
        assert_eq!(crate::gpu_composite::UPLOAD_WAITS.get(), 0);
    }
}
