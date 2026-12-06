//! What a crash report says about the GPU. After a driver reset or a lost device every later GPU
//! call fails, often far from the cause, so the report names the adapter, why the device was
//! lost and the GPU errors no error scope caught before.

use std::sync::{Mutex, PoisonError, TryLockError};

use texturecraft_render::wgpu;

/// Most distinct uncaptured GPU errors a crash report lists
const MAX_ERRORS: usize = 4;
/// Longest error text a crash report quotes; wgpu errors can carry long shader dumps
const MAX_ERROR_CHARS: usize = 300;

static INCIDENT: Mutex<GpuIncident> = Mutex::new(GpuIncident { adapter: None, lost: None, errors: Vec::new() });

/// The viewport device's adapter and what went wrong on it
pub(crate) struct GpuIncident {
    adapter: Option<String>,
    lost: Option<String>,
    errors: Vec<String>,
}

impl GpuIncident {
    fn report(&self) -> String {
        let mut lines = Vec::new();
        if let Some(adapter) = &self.adapter {
            lines.push(format!("GPU: {adapter}"));
        }
        if let Some(lost) = &self.lost {
            lines.push(format!("The GPU device was lost: {lost}"));
        }
        lines.extend(self.errors.iter().map(|error| format!("GPU error before: {error}")));
        lines.iter().map(|line| format!("\n{line}")).collect()
    }
}

fn update(change: impl FnOnce(&mut GpuIncident)) {
    change(&mut INCIDENT.lock().unwrap_or_else(PoisonError::into_inner));
}

/// The adapter the viewport draws with: name, backend, type and driver
pub(crate) fn record_adapter(info: &wgpu::AdapterInfo) {
    let driver = [info.driver.as_str(), info.driver_info.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let adapter = format!("{} ({:?}, {:?}, driver {})", info.name, info.backend, info.device_type, if driver.is_empty() { "unknown" } else { &driver });
    update(|incident| incident.adapter = Some(adapter));
}

/// Whether a lost device was taken by the driver (a reset or a crash), not destroyed on purpose
/// by the app, as it is when the app closes
pub(crate) fn is_reset(reason: wgpu::DeviceLostReason) -> bool {
    reason == wgpu::DeviceLostReason::Unknown
}

pub(crate) fn record_lost(reason: wgpu::DeviceLostReason, message: &str) {
    let lost = if message.is_empty() { format!("{reason:?}") } else { format!("{reason:?}: {message}") };
    update(|incident| incident.lost = Some(lost));
}

pub(crate) fn record_error(error: &str) {
    let error = summarize_error(error);

    update(|incident| {
        if incident.errors.len() < MAX_ERRORS && !incident.errors.contains(&error) {
            incident.errors.push(error);
        }
    });
}

fn summarize_error(error: &str) -> String {
    let mut chars = error.split_whitespace().flat_map(|word| std::iter::once(' ').chain(word.chars())).skip(1);
    let mut summary = String::with_capacity(error.len().min(MAX_ERROR_CHARS));
    summary.extend(chars.by_ref().take(MAX_ERROR_CHARS));
    if chars.next().is_some() {
        summary.push('…');
    }

    summary
}

/// Lines to append to a crash report, each starting with a line break; empty before the GPU started
pub fn crash_report() -> String {
    // A panic while this thread holds the record must not wait for itself
    match INCIDENT.try_lock() {
        Ok(incident) => incident.report(),
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner().report(),
        Err(TryLockError::WouldBlock) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_ERROR_CHARS, summarize_error};

    #[test]
    fn the_report_keeps_a_normalized_unicode_prefix_of_a_long_error() {
        let prefix = "検".repeat(MAX_ERROR_CHARS - 2);
        let exact = format!("  a\t{prefix}  ");
        let long = format!("{exact}\nextra");

        assert_eq!(summarize_error(&exact), format!("a {prefix}"));
        assert_eq!(summarize_error(&long), format!("a {prefix}…"));
        assert_eq!(summarize_error(" \t\n"), "");
    }
}
