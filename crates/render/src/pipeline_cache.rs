//! The app's own pipeline cache on disk. Vulkan drivers hand out what they compiled for a
//! [`wgpu::PipelineCache`]; kept in a file per adapter, driver and app version, the next start
//! reads it back instead of compiling the composite pipelines again. Other backends have no such
//! cache in wgpu and keep relying on the driver's own.
//!
//! The one module of the workspace with `unsafe`: wgpu marks creating a pipeline cache from data
//! unsafe, since the data reaches the driver.

mod disk_pipeline_cache;
mod pipeline_build_scope;
pub(crate) use pipeline_build_scope::PipelineBuildScope;

use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) use disk_pipeline_cache::DiskPipelineCache;

/// The desktop supplies its profile before any render device or baker starts.
static PROFILE: std::sync::OnceLock<(std::path::PathBuf, String)> = std::sync::OnceLock::new();

pub fn set_profile(folder: std::path::PathBuf, app_version: &str) {
    let _ = PROFILE.set((folder, app_version.to_owned()));
}

/// Independent devices keep their snapshots in separate directories so a bake cannot replace the viewport cache.
pub(crate) fn for_device(device: &wgpu::Device, role: &str) -> std::sync::Arc<crate::PipelineCompiles> {
    let compiles = std::sync::Arc::new(crate::PipelineCompiles::default());
    compiles.accepts_device(device);

    // Tests never read or write the user's cache; the cache tests open temporary folders themselves
    if cfg!(any(test, feature = "test-support")) || !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return compiles;
    }

    let location = if let Some((folder, version)) = PROFILE.get() {
        Some((folder.join(role), version.as_str()))
    } else {
        dirs::cache_dir().map(|root| (root.join("texturecraft/shaders").join(role), env!("CARGO_PKG_VERSION")))
    };
    if let Some((folder, version)) = location
        && compiles.open_cache(device, &folder, version)
    {
        log::info!("GPU pipeline cache in {}", folder.display());
    }
    compiles
}

/// The cache file's name for an adapter and app version: wgpu's key (the backend, vendor and
/// device), the driver and its version, and the app version, so an update of either starts a new
/// file instead of reading one that no longer fits. None where wgpu keeps no pipeline cache.
pub fn file_name(info: &wgpu::AdapterInfo, app_version: &str) -> Option<String> {
    let key = wgpu::util::pipeline_cache_key(info)?;
    let mut identity = DefaultHasher::new();
    (info.driver.as_str(), info.driver_info.as_str(), app_version).hash(&mut identity);

    // Bound the filename length while keeping punctuation in the driver identity
    Some(format!("{key}_{:016x}.bin", identity.finish()))
}

#[allow(unsafe_code)]
fn create(device: &wgpu::Device, data: Option<&[u8]>) -> wgpu::PipelineCache {
    // SAFETY: The app trusts its per-user cache directory and writes only snapshots from get_data
    // The disk reader checks snapshot integrity before passing these bytes here
    // wgpu checks adapter compatibility and the cache header before forwarding the snapshot
    unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: Some("tc_pipeline_cache"), data, fallback: false }) }
}
