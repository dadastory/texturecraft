use super::{Arc, AtomicBool, Ordering, Session};

/// A material overview the composite device makes on a worker thread
pub(super) struct OverviewJob {
    pub(super) ts: usize,
    pub(super) result: std::sync::mpsc::Receiver<Result<texturecraft_engine::MaterialOverview, String>>,
    /// Set when the job is dropped (reset, shift change, preview off, the set's composite
    /// arrived): the worker stops before its next composite
    pub(super) cancel: Arc<AtomicBool>,
}

impl Drop for OverviewJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl OverviewJob {
    /// Render `snapshot` of set `ts` on `device` on a new worker thread
    pub(super) fn start(
        ts: usize,
        snapshot: texturecraft_engine::OverviewSnapshot,
        device: Arc<dyn texturecraft_engine::composite_device::CompositeDevice>,
    ) -> Option<OverviewJob> {
        let (sender, result) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        let spawned = std::thread::Builder::new().name("material-overview".into()).spawn(move || {
            // The receiver is gone when the set was reset meanwhile: nothing waits for this one
            let _ = sender.send(snapshot.render(Some(device.as_ref()), Some(&cancelled)));
        });
        match spawned {
            Ok(_) => Some(OverviewJob { ts, result, cancel }),
            Err(error) => {
                log::error!("The material overview could not start: {error}");
                None
            }
        }
    }

    /// The finished overview of `job` and its set, while the set still waits for its material;
    /// a GPU error is shown to the user (no CPU overview stands in for it)
    pub(super) fn take(job: &mut Option<OverviewJob>, session: &Session) -> Option<(usize, texturecraft_engine::MaterialOverview)> {
        let ts = job.as_ref()?.ts;
        let result = match job.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the overview worker stopped".into()),
        };
        *job = None;
        match result {
            Ok(overview) if session.caches.get(ts).is_some_and(|cache| !cache.dirty.is_empty() || !cache.upload.is_empty()) => Some((ts, overview)),
            Ok(_) => None,
            // Shown to the user as the shelf's preview errors are (the log has no reader)
            Err(error) => {
                crate::preview_device::report_error(&format!("texture set {}", ts + 1), &error);
                None
            }
        }
    }
}
