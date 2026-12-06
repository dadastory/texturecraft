use std::ops::Range;

/// Split files, in order, into batches that can render and encode together: each batch's
/// estimated working bytes (`file_bytes`, one per file) fit `budget_bytes`. A file that needs more
/// than the budget alone gets a batch of its own, so every file still exports.
pub(super) fn plan_encode_batches(file_bytes: &[u64], budget_bytes: u64) -> Vec<Range<usize>> {
    let mut batches = Vec::new();
    let mut start = 0;
    let mut batch_bytes = 0u64;
    for (index, &bytes) in file_bytes.iter().enumerate() {
        if index > start && batch_bytes.saturating_add(bytes) > budget_bytes {
            batches.push(start..index);
            start = index;
            batch_bytes = 0;
        }

        batch_bytes = batch_bytes.saturating_add(bytes);
    }

    if start < file_bytes.len() {
        batches.push(start..file_bytes.len());
    }

    batches
}
