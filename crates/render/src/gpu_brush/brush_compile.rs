use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use crate::PipelineCompiles;
use crate::compile_queue::{Priority, Ticket};

pub(super) fn compile_brush_pipeline<T>(device: &wgpu::Device, label: &str, build: impl FnOnce() -> T) -> Result<T, String> {
    crate::gpu_trace::compile_checked(device, label, build)
        .map_err(|error| if crate::gpu_memory::is_device_error(&error) { error } else { crate::gpu_memory::device_error(label, &error) })
}

#[derive(Default)]
pub(super) enum BrushCompile<T> {
    #[default]
    Empty,
    Pending(Mutex<mpsc::Receiver<Result<T, String>>>, Ticket),
    Ready(T),
    Failed(String),
}

impl<T: Clone + Send + 'static> BrushCompile<T> {
    /// `queued`: the priority a warmup queues the compile at; None compiles in place (a stroke)
    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        compiles: &Arc<PipelineCompiles>,
        queued: Option<Priority>,
        build: impl FnOnce(&wgpu::Device) -> Result<T, String> + Send + 'static,
    ) -> Result<Option<T>, String> {
        let foreground = queued.is_none();
        let result = match self {
            Self::Ready(pipeline) => return Ok(Some(pipeline.clone())),
            Self::Failed(error) => Err(error.clone()),
            Self::Pending(receiver, ticket) => {
                let receiver = receiver.get_mut().unwrap_or_else(PoisonError::into_inner);
                if queued == Some(Priority::Interactive) {
                    ticket.promote_to(Priority::Interactive);
                }
                let result = if foreground {
                    // Claim the queued compile or wait for the worker already building this variant
                    ticket.run_now();
                    receiver.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
                } else {
                    receiver.try_recv()
                };
                match result {
                    Ok(result) => result,
                    Err(mpsc::TryRecvError::Empty) => return Ok(None),
                    Err(mpsc::TryRecvError::Disconnected) if foreground => build(device).inspect(|_| compiles.compiled()),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        *self = Self::Empty;
                        return Ok(None);
                    }
                }
            }
            Self::Empty if foreground => build(device).inspect(|_| compiles.compiled()),
            Self::Empty => {
                let priority = queued.unwrap_or(Priority::Interactive);
                let (send, receive) = mpsc::sync_channel(1);
                let (device, owner) = (device.clone(), compiles.clone());
                compiles.start();
                let queued = compiles.device_pipelines().queue.submit(priority, move || {
                    let result = catch_unwind(AssertUnwindSafe(|| build(&device)))
                        .unwrap_or_else(|_| Err(crate::gpu_memory::device_error("GPU brush pipelines", "the compiler stopped unexpectedly")));
                    if result.is_ok() {
                        owner.compiled();
                    }
                    let last = owner.finish();
                    let _ = send.send(result);
                    if last {
                        // A foreground handoff only takes the compile. Publish the disk snapshot on the worker
                        owner.schedule_save();
                    }
                });
                match queued {
                    Ok(ticket) => *self = Self::Pending(Mutex::new(receive), ticket),
                    Err(error) => {
                        compiles.finish();
                        *self = Self::Empty;
                        return Err(error.to_string());
                    }
                }
                return Ok(None);
            }
        };

        match result {
            Ok(pipeline) => {
                *self = Self::Ready(pipeline.clone());
                Ok(Some(pipeline))
            }
            Err(error) => {
                // A lack of memory may pass, whoever polled it: the next stroke compiles again
                *self = if crate::gpu_memory::is_out_of_memory(&error) { Self::Empty } else { Self::Failed(error.clone()) };
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_worker_can_recompile_and_a_driver_panic_is_a_device_error() {
        let Some(gpu) = crate::headless::Headless::for_required_tests() else { return };
        let compiles = gpu.renderer.pipeline_compiles();
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        let mut slot = BrushCompile::Pending(Mutex::new(receiver), Ticket::default());
        assert_eq!(slot.get(&gpu.device, &compiles, None, |_| Ok(7)), Ok(Some(7)));

        let error = compile_brush_pipeline::<()>(&gpu.device, "test brush pipeline", || panic!("driver panic")).unwrap_err();
        assert!(crate::gpu_memory::is_device_error(&error));
    }

    #[test]
    fn a_background_compile_out_of_memory_lets_the_next_stroke_compile_again() {
        let Some(gpu) = crate::headless::Headless::for_required_tests() else { return };
        let compiles = gpu.renderer.pipeline_compiles();
        let (sender, receiver) = mpsc::channel();
        sender.send(Err(crate::gpu_memory::out_of_memory_error("a test brush compile", "simulated"))).unwrap();
        let mut slot = BrushCompile::Pending(Mutex::new(receiver), Ticket::default());
        assert!(slot.get(&gpu.device, &compiles, Some(Priority::Background), |_| Ok(7)).is_err(), "the prewarm poll sees the failure");
        assert_eq!(slot.get(&gpu.device, &compiles, None, |_| Ok(7)), Ok(Some(7)), "the stroke compiles again");
    }
}
