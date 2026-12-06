//! How much GPU memory TextureCraft's cached GPU inputs may hold, and how a lack of it is told apart.
//!
//! Every platform relies on the graphics driver to accept or reject allocations. In Auto the
//! cached inputs grow until an allocation fails, then the compositor frees its caches and tries
//! once more. A megabyte setting additionally evicts the least recently used texture sets'
//! inputs past [`GpuMemoryBudget::bytes`].

mod gpu_memory_budget;
mod staging_budget;
pub(crate) use staging_budget::StagingBudget;
pub(crate) mod upload_budget;

pub use gpu_memory_budget::GpuMemoryBudget;

/// How an error caused by a lack of GPU memory starts
const OUT_OF_MEMORY: &str = "Not enough GPU memory";

/// The memory budget thresholds for desktop and headless devices: none, so wgpu refuses no
/// allocation the driver would accept.
pub fn instance_thresholds() -> wgpu::MemoryBudgetThresholds {
    // An over-budget Vulkan heap can still serve small uniforms (wgpu issue #9745)
    // One instance shares these thresholds across all backends
    wgpu::MemoryBudgetThresholds { for_resource_creation: None, for_device_loss: None }
}

/// Discrete Vulkan adapters can have a small host-visible heap even with plenty of free VRAM.
pub fn configure_device_memory(adapter: &wgpu::Adapter, descriptor: &mut wgpu::DeviceDescriptor<'_>) {
    let info = adapter.get_info();
    if info.backend == wgpu::Backend::Vulkan && info.device_type == wgpu::DeviceType::DiscreteGpu {
        descriptor.memory_hints = wgpu::MemoryHints::MemoryUsage;
    }
}

/// The error for a lack of GPU memory while doing `what`
pub(crate) fn out_of_memory_error(what: &str, cause: &str) -> String {
    format!("{OUT_OF_MEMORY} for {what}. Close other GPU programs or lower the texture resolution. ({cause})")
}

/// Whether `error` comes from a lack of GPU memory
pub fn is_out_of_memory(error: &str) -> bool {
    error.starts_with(OUT_OF_MEMORY)
}

/// How an error the GPU device reported (other than a lack of memory) starts
const DEVICE_ERROR: &str = "The GPU reported an error";

/// The error the GPU device reported while doing `what`
pub(crate) fn device_error(what: &str, cause: &str) -> String {
    format!("{DEVICE_ERROR} in {what}: {cause}")
}

/// Whether `error` is one the GPU device reported (out of memory included), not a refusal to run
/// work on the GPU. Such work is not redone on the CPU: callers show the error.
pub fn is_device_error(error: &str) -> bool {
    // Pipeline compiles wrap the device's error in their own message
    is_out_of_memory(error) || error.contains(DEVICE_ERROR)
}
