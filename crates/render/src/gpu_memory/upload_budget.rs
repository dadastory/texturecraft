use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub(crate) const MATERIAL_CACHE_BUDGET_BUSY: &str = "The GPU cache budget is temporarily in use.";

/// Memory reserved for a background texture and cancellation shared with its owner.
pub(crate) struct UploadBudget {
    available: u64,
    resident_headroom: u64,
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

impl UploadBudget {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn new(available: u64, resident_headroom: u64) -> Self {
        Self { available, resident_headroom, bytes: 0.into(), cancelled: false.into() }
    }

    pub(crate) fn reserve(&self, bytes: u64) -> Result<(), String> {
        self.check()?;
        if bytes > self.resident_headroom {
            return Err("The GPU cache budget has no room for this material input.".into());
        }

        // Working buffers and upload reservations can retire while cached inputs stay resident
        if bytes > self.available {
            return Err(MATERIAL_CACHE_BUDGET_BUSY.into());
        }

        self.bytes.store(bytes, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.is_cancelled() { Err("The background material upload was cancelled.".into()) } else { Ok(()) }
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
}

/// Submit the staged writes and retire their staging memory before starting the next window. A
/// `preview` waits without holding the device ([`wait_for_submission`]).
pub(crate) fn drain(device: &wgpu::Device, queue: &wgpu::Queue, preview: bool) -> Result<(), String> {
    let submission = queue.submit([]);
    #[cfg(all(test, not(target_arch = "wasm32")))]
    crate::gpu_composite::UPLOAD_WAITS.set(crate::gpu_composite::UPLOAD_WAITS.get() + 1);
    #[cfg(not(target_arch = "wasm32"))]
    wait_for_submission(device, queue, Some(submission), preview)?;
    #[cfg(target_arch = "wasm32")]
    let _ = (device, submission, preview);
    Ok(())
}

/// Wait for `submission`. A preview waits for the completion callback and polls without blocking,
/// so it never holds the device (which presenting a frame needs) during the GPU work.
pub(crate) fn wait_for_submission(device: &wgpu::Device, queue: &wgpu::Queue, submission: Option<wgpu::SubmissionIndex>, preview: bool) -> Result<(), String> {
    // Browser callbacks need the event loop to continue, so the web keeps the device's own wait
    if !preview || cfg!(target_arch = "wasm32") {
        return device.poll(wgpu::PollType::Wait { submission_index: submission, timeout: None }).map(drop).map_err(|e| e.to_string());
    }

    let (send, done) = std::sync::mpsc::channel();
    queue.on_submitted_work_done(move || {
        let _ = send.send(());
    });
    loop {
        device.poll(wgpu::PollType::Poll).map_err(|e| e.to_string())?;
        match done.recv_timeout(std::time::Duration::from_millis(1)) {
            Ok(()) => return Ok(()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err("The GPU stopped reporting finished work.".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Submit a background upload's staged writes and let them retire without a blocking wait: the
/// worker polls, so the viewport's own submissions never queue behind its device wait.
pub(crate) fn settle(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(), String> {
    let submission = queue.submit([]);
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Short sleeps for quick writes, backing off to about 2 ms for long ones
        let mut sleep = std::time::Duration::from_micros(200);
        loop {
            match device.poll(wgpu::PollType::Wait { submission_index: Some(submission.clone()), timeout: Some(std::time::Duration::ZERO) }) {
                Ok(_) => return Ok(()),
                Err(wgpu::PollError::Timeout) => {
                    std::thread::sleep(sleep);
                    sleep = (sleep * 2).min(std::time::Duration::from_millis(2));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (device, submission);
        Ok(())
    }
}

/// Paint windows are written in pieces of this size, and a draw keeps at most this much of
/// its paint in staging
pub(crate) const MAX_PENDING_BYTES: u64 = 32 << 20;

/// Limit live staging allocations of an input upload independently of the size of the
/// persistent texture. A larger cold input (an atlas) uploads without a wait.
pub(crate) const INPUT_PENDING_BYTES: u64 = 64 << 20;

/// Count `bytes` more of staged input writes, first retiring the earlier ones when they would pass
/// the input limit. A `preview` waits for them without holding the device.
pub(crate) fn begin_band(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    budget: Option<&UploadBudget>,
    pending: &mut u64,
    bytes: u64,
    preview: bool,
) -> Result<(), String> {
    if *pending + bytes > INPUT_PENDING_BYTES {
        // Background uploads poll for completion so presentation can still use the device
        if budget.is_some() {
            settle(device, queue)?
        } else {
            drain(device, queue, preview)?
        }
        *pending = 0;
    }
    if let Some(budget) = budget {
        budget.check()?;
    }
    *pending += bytes;
    Ok(())
}

/// Write `words` to `buffer` at byte `offset` in pieces of at most the pending limit, each
/// counted against it. A draw waits for its earlier pieces before one would pass the limit, so
/// its window never goes through staging at once. Background preparation never waits: it yields
/// before a window instead, so its pieces only count. A `preview` draw waits without holding
/// the device.
pub(crate) fn write_words(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    background: bool,
    pending: &mut u64,
    (buffer, offset, words): (&wgpu::Buffer, u64, &[u32]),
    preview: bool,
) -> Result<(), String> {
    let piece = MAX_PENDING_BYTES as usize;
    for (i, bytes) in bytemuck::cast_slice::<u32, u8>(words).chunks(piece).enumerate() {
        if !background && *pending > 0 && *pending + bytes.len() as u64 > MAX_PENDING_BYTES {
            drain(device, queue, preview)?;
            *pending = 0;
        }
        *pending += bytes.len() as u64;
        queue.write_buffer(buffer, offset + (i * piece) as u64, bytes);
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::gpu_composite::UPLOAD_WAITS;

    /// A foreground input under the input limit and a background paint window over the piece
    /// limit upload without a blocking wait; only a foreground window over it waits
    #[test]
    fn only_a_foreground_paint_window_over_the_piece_limit_waits() {
        let Some(gpu) = crate::gpu_composite::oracle::headless() else { return };
        let bytes = 40 << 20;
        let words = vec![0u32; bytes as usize / 4];
        let buffer =
            gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes, usage: wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        UPLOAD_WAITS.set(0);
        let mut pending = 0;
        for _ in 0..3 {
            begin_band(&gpu.device, &gpu.queue, None, &mut pending, 16 << 20, false).unwrap();
        }

        assert_eq!(UPLOAD_WAITS.get(), 0, "48 MiB of a foreground input");
        write_words(&gpu.device, &gpu.queue, true, &mut 0, (&buffer, 0, &words), false).unwrap();

        assert_eq!(UPLOAD_WAITS.get(), 0, "a background window");
        write_words(&gpu.device, &gpu.queue, false, &mut 0, (&buffer, 0, &words), false).unwrap();

        assert_eq!(UPLOAD_WAITS.get(), 1, "a foreground window");
        settle(&gpu.device, &gpu.queue).unwrap();
    }
}
