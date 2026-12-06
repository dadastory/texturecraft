use std::ops::Deref;

use crate::log::DEFAULT_SOURCE;
use crate::{LogEntry, LogLevel};

/// The current session's log in occurrence order
#[derive(Clone, Debug, Default)]
pub struct SessionLog {
    entries: Vec<LogEntry>,
    // IDs stay in occurrence order and are never reused after a clear or retain.
    occurrences: Vec<u64>,
    last_occurrence: u64,
}

impl PartialEq for SessionLog {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for SessionLog {}

#[cfg(not(target_arch = "wasm32"))]
static PERFORMANCE_LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Size at which the local performance log moves to `<name>.1`: 4 MiB holds many thousands of one-line
/// timings (a long session), and with the one rotated copy the diagnostic files stay under 8 MiB
#[cfg(not(target_arch = "wasm32"))]
const PERFORMANCE_LOG_CAP_BYTES: u64 = 4 * 1024 * 1024;

/// Append `line` to the log at `path`, first moving a log that `line` would take past `cap_bytes`
/// to `<path>.1` (replacing an older copy). Failures are ignored: logging never fails the caller.
#[cfg(not(target_arch = "wasm32"))]
fn append_capped(path: &std::path::Path, line: &str, cap_bytes: u64) {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }

    let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    if size.saturating_add(line.len() as u64) > cap_bytes {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        // When the rename fails (a locked or read-only copy) start over instead of growing
        if std::fs::rename(path, &rotated).is_err() {
            options.truncate(true).append(false).write(true);
        }
    }

    if let Ok(mut file) = options.open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn set_performance_log_path(path: std::path::PathBuf) {
    let _ = PERFORMANCE_LOG.set(path);
}

impl SessionLog {
    pub fn new() -> SessionLog {
        Self::default()
    }

    pub fn entries(&self) -> &[LogEntry] {
        &self.entries
    }

    /// Entries added after a previous occurrence in this log, in append order.
    /// Pass zero to start at the beginning.
    pub fn entries_after(&self, occurrence: u64) -> impl Iterator<Item = (u64, &LogEntry)> {
        let start = self.occurrences.partition_point(|&id| id <= occurrence);
        self.occurrences[start..].iter().copied().zip(&self.entries[start..])
    }

    fn record(&mut self, entry: LogEntry) {
        self.last_occurrence += 1;
        self.occurrences.push(self.last_occurrence);
        self.entries.push(entry);
    }

    /// An info entry without a source of its own
    pub fn push(&mut self, message: String) {
        self.record(LogEntry::new(LogLevel::Info, DEFAULT_SOURCE, message));
    }

    pub fn info(&mut self, source: &str, message: impl Into<String>) {
        self.record(LogEntry::new(LogLevel::Info, source, message));
    }

    /// Keep timings in the session log and, on desktop, in the local diagnostic log.
    pub fn performance(&mut self, message: impl Into<String>) {
        let entry = LogEntry::new(LogLevel::Info, "Performance", message);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = PERFORMANCE_LOG.get() {
            append_capped(path, &format!("[{}] {}\n", entry.time.to_rfc3339(), entry.message), PERFORMANCE_LOG_CAP_BYTES);
        }
        self.record(entry);
    }

    pub fn warn(&mut self, source: &str, message: impl Into<String>) {
        self.record(LogEntry::new(LogLevel::Warning, source, message));
    }

    pub fn error(&mut self, source: &str, message: impl Into<String>) {
        self.record(LogEntry::new(LogLevel::Error, source, message));
    }

    /// Several warnings of one source
    pub fn warnings(&mut self, source: &str, messages: impl IntoIterator<Item = String>) {
        for message in messages {
            self.warn(source, message);
        }
    }

    /// Append the entries of another store
    pub fn append(&mut self, other: SessionLog) {
        for entry in other.entries {
            self.record(entry);
        }
    }

    /// Put the entries of `earlier` before this log's; every entry gets a new occurrence after
    /// the ones this log handed out, so none is reused
    pub(crate) fn prepend(&mut self, earlier: SessionLog) {
        let mut merged = SessionLog { last_occurrence: self.last_occurrence, ..SessionLog::default() };
        for entry in earlier.entries.into_iter().chain(std::mem::take(&mut self.entries)) {
            merged.record(entry);
        }
        *self = merged;
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.occurrences.clear();
    }

    /// Drop the entries for which `keep` is false
    pub fn retain(&mut self, keep: impl FnMut(&LogEntry) -> bool) {
        // Evaluate the predicate once and apply the same decisions to both vectors.
        let kept: Vec<_> = self.entries.iter().map(keep).collect();
        let mut decisions = kept.iter().copied();
        self.entries.retain(|_| decisions.next().unwrap_or_default());
        let mut decisions = kept.into_iter();
        self.occurrences.retain(|_| decisions.next().unwrap_or_default());
    }
}

impl Deref for SessionLog {
    type Target = [LogEntry];
    fn deref(&self) -> &[LogEntry] {
        &self.entries
    }
}

impl<'a> IntoIterator for &'a SessionLog {
    type Item = &'a LogEntry;
    type IntoIter = std::slice::Iter<'a, LogEntry>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::SessionLog;

    /// A log at its cap moves to `<name>.1` and a new one starts, so the files stay bounded
    /// and no line is lost or split
    #[test]
    fn the_performance_log_rotates_at_its_cap() {
        let dir = std::env::temp_dir().join(format!("texturecraft-perf-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("performance.log");
        let rotated = dir.join("performance.log.1");

        for index in 0..10 {
            super::append_capped(&path, &format!("line {index}\n"), 40);
        }

        let current = std::fs::read_to_string(&path).unwrap();
        let older = std::fs::read_to_string(&rotated).unwrap();
        assert!(current.len() <= 40 && older.len() <= 40, "{} and {} bytes", current.len(), older.len());
        assert!(current.ends_with("line 9\n"), "the newest line is in the current log");
        assert!(older.starts_with("line "), "the rotated copy holds whole lines: {older:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Entries put before a log keep their order and get occurrences after the ones the log
    /// handed out, so a reader past them still reads every later entry
    #[test]
    fn prepended_entries_come_first_with_new_occurrences() {
        let mut log = SessionLog::new();
        log.push("opened".into());
        let mut earlier = SessionLog::new();
        earlier.performance("decoded");

        log.prepend(earlier);
        log.push("later".into());

        let messages: Vec<&str> = log.entries().iter().map(|entry| entry.message.as_str()).collect();
        assert_eq!(messages, ["decoded", "opened", "later"]);
        let occurrences: Vec<u64> = log.entries_after(0).map(|(occurrence, _)| occurrence).collect();
        assert_eq!(occurrences, [2, 3, 4]);
    }
}
