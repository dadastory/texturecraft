use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::gpu_composite::MaterialCacheAccounting;

/// Counts one cache buffer until its last CPU owner and tracked GPU submission release it.
pub(super) struct CacheBufferCharge {
    pub(super) accounting: Arc<MaterialCacheAccounting>,
    bytes: u64,
}

impl CacheBufferCharge {
    pub(super) fn new(accounting: &Arc<MaterialCacheAccounting>, bytes: u64) -> Arc<Self> {
        accounting.bytes.fetch_add(bytes, Ordering::Relaxed);
        Arc::new(Self { accounting: accounting.clone(), bytes })
    }
}

impl Drop for CacheBufferCharge {
    fn drop(&mut self) {
        self.accounting.bytes.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}
