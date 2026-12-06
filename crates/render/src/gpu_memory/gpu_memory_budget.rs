/// The GPU memory budget setting: automatic, or a number of megabytes the user chose
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryBudget {
    /// The user's budget in bytes; None is automatic
    pub chosen_bytes: Option<u64>,
}

impl GpuMemoryBudget {
    /// The setting's value: 0 is automatic
    pub fn from_megabytes(megabytes: u32) -> Self {
        Self { chosen_bytes: (megabytes > 0).then(|| u64::from(megabytes) << 20) }
    }

    /// Bytes the cached inputs may hold before the least recently used are evicted: no limit in
    /// Auto, where only the GPU's refusal of an allocation evicts them
    pub fn bytes(self) -> u64 {
        self.chosen_bytes.unwrap_or(u64::MAX)
    }
}
