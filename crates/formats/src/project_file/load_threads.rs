//! Decode native project entries in parallel and apply each window in archive order.

use std::io::{Read, Seek};

use zip::ZipArchive;

use super::Charged;
use super::decoded_entry::DecodedEntry;

/// Opens an independent reader of the same archive for one worker.
pub(super) type OpenWorker<'a, R> = dyn Fn() -> std::io::Result<R> + Sync + 'a;

/// File work leaves the configured number of cores for the UI. The browser uses one thread.
pub(super) fn workers(entries: usize) -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        cores.saturating_sub(super::reserved_cores()).max(1).min(entries)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = entries;
        1
    }
}

// Limit declared bytes decoded ahead of application; a larger entry is read alone
pub(super) const MAX_PENDING_BYTES: u64 = 1 << 30;

// Bound scheduling storage without spawning a new group for every few tiny entries
const MAX_WINDOW_ENTRIES: usize = 1024;

pub(super) fn window_end<R: Read + Seek>(zip: &ZipArchive<R>, start: usize, workers: usize, pending_bytes: u64) -> usize {
    if workers <= 1 {
        return zip.len();
    }

    let end = start.saturating_add(MAX_WINDOW_ENTRIES).min(zip.len());
    let mut remaining_bytes = pending_bytes;
    for index in start..end {
        let entry_bytes = zip.by_index_data(index).map_or(0, |entry| entry.size());
        let Some(remaining) = remaining_bytes.checked_sub(entry_bytes) else {
            return index.max(start + 1);
        };

        remaining_bytes = remaining;
    }

    end
}

/// Decode one window. The caller reads empty slots from its original reader in archive order.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn decode_window<R: Read + Seek, W: Read + Seek>(
    zip: &ZipArchive<R>,
    window: std::ops::Range<usize>,
    open: &OpenWorker<'_, W>,
    workers: usize,
    decode: impl Fn(zip::result::ZipResult<zip::read::ZipFile<'_, W>>) -> Charged<DecodedEntry> + Sync,
) -> Vec<Option<Charged<DecodedEntry>>> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let workers = workers.min(window.len());
    if workers <= 1 {
        return Vec::new();
    }

    // Use the validated ZIP index for every reader instead of parsing it again per worker
    let metadata = zip.metadata();
    let results: Vec<_> = (0..window.len()).map(|_| Mutex::new(None)).collect();

    // Start with the largest entries to avoid leaving one long decode at the end
    let mut order: Vec<usize> = window.clone().collect();
    order.sort_by_key(|&index| std::cmp::Reverse(metadata.entry(index).map_or(0, |entry| entry.compressed_size())));

    let next = AtomicUsize::new(0);
    let first_error = AtomicUsize::new(usize::MAX);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let worker = std::thread::Builder::new().spawn_scoped(scope, || {
                let mut reader = None;
                while let Some(&index) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if index > first_error.load(Ordering::Relaxed) {
                        continue;
                    }

                    if reader.is_none() {
                        // A reader setup failure leaves this entry for the coordinator
                        let Ok(opened) = open() else { return };

                        reader = Some(opened);
                    }

                    let Some(reader) = reader.as_mut() else { continue };

                    let result = catch_unwind(AssertUnwindSafe(|| {
                        let entry = metadata.entry(index).and_then(|entry| entry.with_reader(reader, zip::ZipReadOptions::new()));
                        decode(entry)
                    }))
                    .unwrap_or_else(|_| (0, Err(crate::malformed(super::KIND, "the parser failed on this file"))));
                    if result.1.is_err() {
                        first_error.fetch_min(index, Ordering::Relaxed);
                    }

                    if let Some(slot) = results.get(index - window.start) {
                        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
                    }
                }
            });

            if worker.is_err() {
                break;
            }
        }
    });

    results.into_iter().map(|slot| slot.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).collect()
}

#[cfg(target_arch = "wasm32")]
pub(super) fn decode_window<R: Read + Seek, W: Read + Seek>(
    _zip: &ZipArchive<R>,
    _window: std::ops::Range<usize>,
    _open: &OpenWorker<'_, W>,
    _workers: usize,
    _decode: impl Fn(zip::result::ZipResult<zip::read::ZipFile<'_, W>>) -> Charged<DecodedEntry> + Sync,
) -> Vec<Option<Charged<DecodedEntry>>> {
    Vec::new()
}
