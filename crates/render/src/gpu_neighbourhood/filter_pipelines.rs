use std::sync::{Arc, Mutex, PoisonError, TryLockError, mpsc};

use super::{NeighbourhoodGpu, filter_compile_state::FilterCompileState};
use crate::{PipelineCompiles, compile_queue::Priority};

/// One set of spatial filter kernels per live device, shared by its viewport and previews.
#[derive(Default)]
pub(crate) struct FilterPipelines(Mutex<FilterCompileState>);

impl FilterPipelines {
    pub(crate) fn get(
        &self,
        device: &wgpu::Device,
        compiles: &Arc<PipelineCompiles>,
        asynchronous: bool,
        shared_test_kernels: bool,
        priority: Priority,
    ) -> Result<Option<NeighbourhoodGpu>, String> {
        let mut state = if asynchronous {
            match self.0.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
            }
        } else {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        };
        let compile = move |device: &wgpu::Device, compiles: &PipelineCompiles| {
            crate::gpu_trace::compile_checked(device, "GPU spatial filter pipelines", || {
                if shared_test_kernels { NeighbourhoodGpu::for_device(device, true) } else { NeighbourhoodGpu::new(device, compiles.cache()) }
            })
        };
        let result = match &mut *state {
            FilterCompileState::Empty if asynchronous => {
                let (device, owner) = (device.clone(), compiles.clone());
                let (receive, ticket) = compiles.device_pipelines().queue.submit_pipeline(priority, compiles, move || compile(&device, &owner))?;
                *state = FilterCompileState::Compiling(receive, ticket);
                return Ok(None);
            }

            FilterCompileState::Empty => compile(device, compiles).inspect(|_| compiles.compiled()),
            FilterCompileState::Compiling(worker, ticket) => {
                ticket.observe(compiles);
                ticket.promote_to(priority);

                let result = if asynchronous {
                    worker.try_recv()
                } else {
                    // Compile a still-queued job here and wait only for one a worker started
                    ticket.run_now();
                    worker.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
                };
                match result {
                    Ok(result) => result,
                    Err(mpsc::TryRecvError::Empty) => return Ok(None),
                    Err(mpsc::TryRecvError::Disconnected) => Err("The GPU filter compilation worker stopped.".into()),
                }
            }
            FilterCompileState::Ready(kernels) => return Ok(Some(kernels.clone())),
            FilterCompileState::Failed(error) => return Err(error.clone()),
        };
        let kernels = result.inspect_err(|error| {
            *state = if crate::gpu_memory::is_out_of_memory(error) { FilterCompileState::Empty } else { FilterCompileState::Failed(error.clone()) };
        })?;
        *state = FilterCompileState::Ready(kernels.clone());
        Ok(Some(kernels))
    }
}
