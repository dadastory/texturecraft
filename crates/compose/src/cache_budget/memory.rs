/// The system's memory, in bytes (0 when the system does not say)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
}

impl Memory {
    pub(super) fn cache_cap(self, configured: Option<usize>) -> Option<usize> {
        // Keep the former CPU cache allowance when Auto cannot observe pressure
        const UNREPORTED_MEMORY_CAP_BYTES: usize = 256 * super::BYTES_PER_MIB;

        configured.or_else(|| (self.total == 0).then_some(UNREPORTED_MEMORY_CAP_BYTES))
    }
}
