#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{Receiver, TryRecvError};

/// A pipeline awaiting compilation or holding its result
pub(super) enum PipelineSlot {
    Ready(wgpu::ComputePipeline),
    #[cfg(not(target_arch = "wasm32"))]
    Compiling(Receiver<Result<wgpu::ComputePipeline, String>>, crate::compile_queue::Ticket),
    #[cfg(not(target_arch = "wasm32"))]
    Failed(String),
}

impl PipelineSlot {
    /// The pipeline once compiled (None while it compiles), or why it never will be; `wait`
    /// waits for a compile in flight (a caller that compiles in place, after a pre-warm started
    /// one on a worker thread)
    pub(super) fn ready(&mut self, wait: bool, priority: crate::compile_queue::Priority) -> Result<Option<wgpu::ComputePipeline>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if let PipelineSlot::Compiling(compiled, ticket) = self {
            ticket.promote_to(priority);
            let result = if wait {
                // A synchronous caller compiles a still-queued job itself and waits only for one a worker started
                ticket.run_now();
                compiled.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                compiled.try_recv()
            };
            *self = match result {
                Ok(Ok(pipeline)) => PipelineSlot::Ready(pipeline),
                Ok(Err(error)) => PipelineSlot::Failed(error),
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => PipelineSlot::Failed("GPU pipeline compilation ended without a result".into()),
            };
        }

        #[cfg(target_arch = "wasm32")]
        let _ = (wait, priority);
        match self {
            PipelineSlot::Ready(pipeline) => Ok(Some(pipeline.clone())),
            #[cfg(not(target_arch = "wasm32"))]
            PipelineSlot::Compiling(..) => Ok(None),
            #[cfg(not(target_arch = "wasm32"))]
            PipelineSlot::Failed(error) => Err(error.clone()),
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::PipelineSlot;
    use crate::compile_queue::{CompileQueue, Priority};
    use std::sync::{Arc, mpsc};

    /// A synchronous caller (flatten, a single capture) compiles a still-queued job itself
    /// instead of waiting behind the background pool
    #[test]
    fn a_synchronous_wait_compiles_a_queued_job_in_place() {
        let Some(gpu) = crate::headless::Headless::for_required_tests() else { return };
        let layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor::default());
        let module = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl("@compute @workgroup_size(1) fn ready() {}".into()),
        });
        let pipeline = gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&layout),
            module: &module,
            entry_point: Some("ready"),
            compilation_options: Default::default(),
            cache: None,
        });

        // The only background worker is busy until the test ends
        let queue = Arc::new(CompileQueue::with_background_workers(1));
        let (unblock, blocked) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel();
        queue
            .submit(Priority::Background, move || {
                started.send(()).unwrap();
                let _ = blocked.recv_timeout(std::time::Duration::from_secs(10));
            })
            .unwrap();
        running.recv().unwrap();

        let (send, compiled) = mpsc::sync_channel(1);
        let (ran, on) = mpsc::channel();
        let ticket = queue
            .submit(Priority::Background, move || {
                ran.send(std::thread::current().id()).unwrap();
                send.send(Ok(pipeline)).unwrap();
            })
            .unwrap();
        let mut slot = PipelineSlot::Compiling(compiled, ticket);
        assert!(slot.ready(true, Priority::Background).unwrap().is_some());
        assert_eq!(on.recv().unwrap(), std::thread::current().id(), "the waiting caller compiled the queued job");
        drop(unblock);
    }
}
