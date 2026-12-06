//! A windowless wgpu device for CLI renders, screenshots and GPU tests.

use crate::Renderer;

mod test_gpu_turn;
#[doc(hidden)]
pub use test_gpu_turn::TestGpuTurn;

pub struct Headless {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Renderer,
    pub adapter_name: String,
    /// A test's turn on the GPU ([`Headless::for_tests`]), dropped after the device
    _serial: Option<TestGpuTurn>,
    /// Whether this is the device the tests of the process share ([`Headless::for_tests`]),
    /// whose compiled pipelines they share too
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) shared_test_device: bool,
}

// Devices with pipeline caches need a common wgpu resource namespace
static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();

/// Use the window's resource namespace for independent bake and background render devices.
pub fn use_window_instance(instance: &wgpu::Instance) -> bool {
    INSTANCE.get_or_init(|| instance.clone()) == instance
}

fn instance(backends: wgpu::Backends) -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    descriptor.backends = backends;
    descriptor.memory_budget_thresholds = crate::gpu_memory::instance_thresholds();
    wgpu::Instance::new(descriptor)
}

/// The adapter for work without a window (renders, path tracing, GPU baking). Like the desktop app,
/// it honours `WGPU_ADAPTER_NAME` (part of the adapter's name or backend, any case) and `WGPU_POWER_PREF`
/// (`high`, the default, `low` or `none`); the instance reads wgpu's other variables
/// (`WGPU_BACKEND`, `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER`, ...).
pub fn adapter() -> Result<wgpu::Adapter, String> {
    let enabled = wgpu::Backends::from_env().unwrap_or_default() & wgpu::Instance::enabled_backend_features();
    let shared = enabled - wgpu::Backends::GL;
    let mut adapters = Vec::new();
    if !shared.is_empty() {
        let native = INSTANCE.get_or_init(|| instance(shared));
        adapters = pollster::block_on(native.enumerate_adapters(shared));
    }

    // wgpu gives each GL adapter its own lock, but all adapters on one instance use the same EGL context
    if enabled.contains(wgpu::Backends::GL) {
        let gl = instance(wgpu::Backends::GL);
        adapters.extend(pollster::block_on(gl.enumerate_adapters(wgpu::Backends::GL)));
    }

    let infos: Vec<_> = adapters.iter().map(wgpu::Adapter::get_info).collect();
    let power = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance);
    let named = std::env::var("WGPU_ADAPTER_NAME").ok().and_then(|name| {
        let chosen = pick_adapter(&infos, &name, power);
        if chosen.is_none() {
            log::warn!("no GPU adapter matches WGPU_ADAPTER_NAME `{name}`; choosing by power preference");
        }

        chosen
    });
    let chosen = named.or_else(|| match power {
        wgpu::PowerPreference::None => Some(0),
        _ => pick_adapter(&infos, "", power),
    });
    chosen.and_then(|i| adapters.into_iter().nth(i)).ok_or_else(|| format!("no GPU adapter for {enabled:?}"))
}

/// Which of `infos` `WGPU_ADAPTER_NAME=name` picks. Several adapters may match (the same GPU on two
/// backends, two GPUs of one vendor): rank them as the desktop app's selector does, hardware before
/// software, then `power`, then native backends before OpenGL, then the listing order.
fn pick_adapter(infos: &[wgpu::AdapterInfo], name: &str, power: wgpu::PowerPreference) -> Option<usize> {
    use wgpu::{Backend, DeviceType, PowerPreference};
    let wanted = name.to_lowercase();
    infos
        .iter()
        .enumerate()
        .filter(|(_, info)| info.name.to_lowercase().contains(&wanted) || format!("{:?}", info.backend).to_lowercase().contains(&wanted))
        .min_by_key(|(index, info)| {
            let lower = info.name.to_lowercase();
            let software = info.device_type == DeviceType::Cpu || ["llvmpipe", "lavapipe", "warp"].iter().any(|s| lower.contains(s));
            let power_rank = match (power, info.device_type) {
                (PowerPreference::None, DeviceType::Cpu) => 1,
                (PowerPreference::None, _) => 0,
                (PowerPreference::LowPower, DeviceType::IntegratedGpu) | (PowerPreference::HighPerformance, DeviceType::DiscreteGpu) => 0,
                (PowerPreference::LowPower, DeviceType::DiscreteGpu) | (PowerPreference::HighPerformance, DeviceType::IntegratedGpu) => 1,
                (_, DeviceType::Other) => 2,
                (_, DeviceType::VirtualGpu) => 3,
                (_, DeviceType::Cpu) => 4,
            };
            let backend_rank = match (power, info.backend) {
                (PowerPreference::None, _) | (_, Backend::Vulkan | Backend::Metal | Backend::Dx12) => 0,
                (_, Backend::Gl) => 1,
                _ => 2,
            };
            (software, power_rank, backend_rank, *index)
        })
        .map(|(index, _)| index)
}

/// A device on `adapter` with all its limits. The viewport draws with fragment passes only, so an
/// adapter without compute shaders (WebGL2-class, or the GL driver WSL2 offers on an integrated GPU)
/// still renders it; the GPU path tracer checks the device's limits itself.
#[cfg(test)]
fn device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue), String> {
    device_with_limits(adapter, adapter.limits())
}

fn device_with_limits(adapter: &wgpu::Adapter, limits: wgpu::Limits) -> Result<(wgpu::Device, wgpu::Queue), String> {
    // The pipeline cache where the adapter keeps one (Vulkan), as the desktop app asks for it
    let required_features = adapter.features() & wgpu::Features::PIPELINE_CACHE;
    let mut desc = wgpu::DeviceDescriptor { label: Some("tc_headless"), required_features, required_limits: limits, ..Default::default() };
    crate::gpu_memory::configure_device_memory(adapter, &mut desc);
    pollster::block_on(adapter.request_device(&desc)).map_err(|e| format!("no GPU device on {}: {e}", adapter.get_info().name))
}

impl Headless {
    /// Create a device on the default adapter with every limit it reports. Errors when no GPU
    /// (or software) adapter exists.
    pub fn new() -> Result<Headless, String> {
        // The render crate's tests take turns and share a software adapter's device (`for_tests`)
        #[cfg(all(test, not(target_arch = "wasm32")))]
        return Self::for_tests();
        #[allow(unreachable_code)]
        Self::with_limits(crate::device_limits)
    }

    /// A windowless compositor on a hardware adapter, matching the viewport's software and GL fallback
    pub fn for_compositing() -> Result<Headless, String> {
        let adapter = adapter()?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu || info.backend == wgpu::Backend::Gl {
            return Err(format!("{} ({:?}) composites layers on the CPU", info.name, info.backend));
        }

        Self::from_adapter(adapter, crate::device_limits, None, Some("flatten"))
    }

    /// [`Headless::new`] for a test: the device lives in a turn of its own, so no two tests of
    /// the process touch a GPU at once. Wgpu's GL backend gives up on a context another thread
    /// holds for long (llvmpipe on few cores), and the NVIDIA driver can deadlock when one test
    /// destroys its device while another records commands on its own. A thread that already
    /// holds a turn takes another at once.
    ///
    /// CPU adapters run GPU tests only when explicitly requested for Lavapipe or DX12/FXC.
    /// In the render crate's tests and with the `test-support` feature, the tests of a process
    /// also share one device and its compiled pipelines on a software adapter (llvmpipe, lavapipe:
    /// compiling dominates their time, and llvmpipe keeps what it compiled until the process ends).
    /// A hardware adapter gives each test a device of its own, which its end destroys.
    pub fn for_tests() -> Result<Headless, String> {
        let turn = TestGpuTurn::take();
        #[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
        if let Some((device, queue, adapter_name)) = shared_test_device()? {
            let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
            renderer.share_test_pipelines();
            return Ok(Headless {
                device,
                queue,
                renderer,
                adapter_name,
                _serial: Some(turn),
                #[cfg(all(test, not(target_arch = "wasm32")))]
                shared_test_device: true,
            });
        }

        Self::from_adapter(test_adapter()?, crate::device_limits, Some(turn), None)
    }

    /// [`Headless::for_tests`] for an adapter-backed assertion. Set `TC_CI_LAVAPIPE` or
    /// `TC_CI_DX12_FXC` when a missing adapter should fail the test.
    pub fn for_required_tests() -> Option<Headless> {
        match Self::for_tests() {
            Ok(gpu) => Some(gpu),
            Err(error) => {
                let required = required_test_adapter();
                assert!(required.is_none(), "{} is set but the GPU is unavailable: {error}", required.unwrap_or_default());
                eprintln!("skipping GPU assertions: {error}");
                None
            }
        }
    }

    /// [`Headless::new`] with the limits `limits` picks for the adapter (a test of a smaller GPU).
    pub fn with_limits(limits: impl FnOnce(&wgpu::Adapter) -> wgpu::Limits) -> Result<Headless, String> {
        Self::from_adapter(adapter()?, limits, None, Some("headless"))
    }

    /// A private test device for exercising a specific limit or a cold pipeline cache.
    pub fn for_tests_with_limits(limits: impl FnOnce(&wgpu::Adapter) -> wgpu::Limits) -> Result<Headless, String> {
        let turn = TestGpuTurn::take();
        Self::from_adapter(test_adapter()?, limits, Some(turn), None)
    }

    fn from_adapter(
        adapter: wgpu::Adapter,
        limits: impl FnOnce(&wgpu::Adapter) -> wgpu::Limits,
        turn: Option<TestGpuTurn>,
        cache_role: Option<&str>,
    ) -> Result<Headless, String> {
        let adapter_name = adapter.get_info().name;
        let (device, queue) = device_with_limits(&adapter, limits(&adapter))?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = match cache_role {
            Some(role) => crate::gpu_trace::scoped(&device, "headless renderer setup", || {
                Renderer::new_with_compiles(&device, &queue, format, crate::pipeline_cache::for_device(&device, role))
            })?,
            None => Renderer::new(&device, &queue, format),
        };
        Ok(Headless {
            device,
            queue,
            renderer,
            adapter_name,
            _serial: turn,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            shared_test_device: false,
        })
    }

    /// A device whose buffers are capped at `bytes` (or the adapter's own limit when that is lower),
    /// so tests of "too big for this GPU" paths do not depend on how large the machine's limits are.
    #[cfg(test)]
    pub(crate) fn with_buffer_cap(bytes: u64) -> Result<Headless, String> {
        Self::for_tests_with_limits(|adapter| {
            let mut limits = adapter.limits();
            limits.max_buffer_size = limits.max_buffer_size.min(bytes);
            limits.max_storage_buffer_binding_size = limits.max_storage_buffer_binding_size.min(bytes);
            limits
        })
    }

    /// Render a frame and read it back as RGBA8 (sRGB-encoded).
    pub fn render(&mut self, frame: &crate::Frame) -> Option<(u32, u32, Vec<u8>)> {
        self.renderer.submit_view(&self.device, &self.queue, frame);
        self.renderer.read_view(&self.device, &self.queue, frame.view_id)
    }
}

fn required_test_adapter() -> Option<&'static str> {
    ["TC_CI_LAVAPIPE", "TC_CI_DX12_FXC"].into_iter().find(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Keep driver compilation and readback off CPU-only hosts during ordinary GPU tests.
/// Coverage builds (`cfg(coverage)`) still exercise the Vulkan Lavapipe adapter so GPU
/// compositor, brush, and render passes are measured on hosted Linux runners.
fn test_adapter() -> Result<wgpu::Adapter, String> {
    let adapter = adapter()?;
    let info = adapter.get_info();
    let coverage_vulkan = cfg!(coverage) && info.backend == wgpu::Backend::Vulkan;
    if info.device_type == wgpu::DeviceType::Cpu && required_test_adapter().is_none() && !coverage_vulkan {
        return Err(format!("{} is a software renderer", info.name));
    }

    Ok(adapter)
}

/// The device of [`shared_test_device`]
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
static SHARED_TEST_DEVICE: std::sync::OnceLock<Result<Option<SharedTestDevice>, String>> = std::sync::OnceLock::new();

/// A device, its queue and its adapter's name
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
type SharedTestDevice = (wgpu::Device, wgpu::Queue, String);

/// The device a process's tests share on a software adapter ([`Headless::for_tests`]); None on
/// a hardware adapter
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
fn shared_test_device() -> Result<Option<SharedTestDevice>, String> {
    SHARED_TEST_DEVICE
        .get_or_init(|| {
            let adapter = test_adapter()?;
            let info = adapter.get_info();
            if !shares_test_device(&info) {
                return Ok(None);
            }

            let (device, queue) = device_with_limits(&adapter, crate::device_limits(&adapter))?;
            Ok(Some((device, queue, info.name)))
        })
        .clone()
}

/// Whether tests share one device on this adapter: a software one (GL here is llvmpipe or a
/// desktop driver behind EGL, which keeps its compiled programs as long, so GL always shares)
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
pub(crate) fn shares_test_device(info: &wgpu::AdapterInfo) -> bool {
    info.backend == wgpu::Backend::Gl || info.device_type == wgpu::DeviceType::Cpu
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::{Headless, Renderer, device, pick_adapter};

    /// A run explicitly requesting Lavapipe must exercise the Vulkan software adapter.
    #[test]
    fn ci_uses_lavapipe() {
        if std::env::var_os("TC_CI_LAVAPIPE").is_none() {
            return;
        }

        let gpu = Headless::new().expect("the CI Vulkan adapter must be available");
        let adapter = gpu.device.adapter_info();
        assert_eq!(adapter.backend, wgpu::Backend::Vulkan, "{adapter:?}");
        assert_eq!(adapter.device_type, wgpu::DeviceType::Cpu, "{adapter:?}");
        assert!(adapter.name.starts_with("llvmpipe"), "{adapter:?}");
        assert!(crate::gpu_composite::GpuCompositor::supports(&gpu.device), "{adapter:?}");
        eprintln!("CI renderer adapter: {adapter:?}");
    }

    /// An adapter without compute shaders still gets a device for the viewport. wgpu's noop backend
    /// stands in for one (WSL2's GL driver on an Intel GPU, a WebGL2-class GPU): asking it for
    /// `Limits::default()` failed with "Limit 'max_compute_workgroups_per_dimension' value 65535 is
    /// better than allowed 0".
    #[test]
    fn an_adapter_without_compute_shaders_gets_a_device() {
        // A larger texture limit reveals a device silently capped at the WebGL2 defaults
        let limits = wgpu::Limits { max_texture_dimension_2d: 8192, ..wgpu::Limits::downlevel_webgl2_defaults() };
        let noop = wgpu::NoopBackendOptions { enable: true, limits: Some(limits), ..Default::default() };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::NOOP,
            backend_options: wgpu::BackendOptions { noop, ..Default::default() },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
        let advertised = adapter.limits();
        assert_eq!(advertised.max_compute_workgroups_per_dimension, 0);

        let headless = Headless::from_adapter(adapter, crate::device_limits, None, None).unwrap();
        assert_eq!(headless.device.limits(), advertised);
    }

    fn info(name: &str, device_type: wgpu::DeviceType, backend: wgpu::Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo { name: name.into(), ..wgpu::AdapterInfo::new(device_type, backend) }
    }

    /// A `WGPU_ADAPTER_NAME` that several adapters match still follows `WGPU_POWER_PREF`, and an
    /// empty one matches them all.
    #[test]
    fn a_name_several_adapters_match_follows_the_power_preference() {
        use wgpu::{Backend::*, DeviceType::*, PowerPreference as P};
        let gpus = [
            info("Intel(R) Iris(R) Xe Graphics", IntegratedGpu, Vulkan),
            info("Intel(R) Arc(TM) A770", DiscreteGpu, Vulkan),
            info("llvmpipe (LLVM 15)", Cpu, Gl),
        ];
        assert_eq!(pick_adapter(&gpus, "intel", P::HighPerformance), Some(1));
        assert_eq!(pick_adapter(&gpus, "intel", P::LowPower), Some(0));
        assert_eq!(pick_adapter(&gpus, "INTEL", P::None), Some(0));
        assert_eq!(pick_adapter(&gpus, "", P::HighPerformance), Some(1));
        assert_eq!(pick_adapter(&gpus, "llvm", P::HighPerformance), Some(2));
        assert_eq!(pick_adapter(&gpus, "gl", P::HighPerformance), Some(2));
        assert_eq!(pick_adapter(&gpus, "nvidia", P::HighPerformance), None);
        // One GPU on two backends: the native one before OpenGL.
        let twice = [info("D3D12 (NVIDIA GeForce RTX 4050)", DiscreteGpu, Gl), info("Microsoft Direct3D12 (NVIDIA GeForce RTX 4050)", DiscreteGpu, Vulkan)];
        assert_eq!(pick_adapter(&twice, "rtx 4050", P::HighPerformance), Some(1));
    }

    /// On an adapter with WebGL2-class limits (no compute shaders) the viewport renderer still builds,
    /// the GPU path tracer and the GPU baker each refuse with a message instead of panicking.
    #[test]
    fn an_adapter_without_compute_shaders_gets_an_error_not_a_panic() {
        let noop = wgpu::NoopBackendOptions { enable: true, limits: Some(wgpu::Limits::downlevel_webgl2_defaults()), ..Default::default() };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::NOOP,
            backend_options: wgpu::BackendOptions { noop, ..Default::default() },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
        let (device, queue) = device(&adapter).unwrap();
        let _renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
        assert!(!crate::gpu_trace::GpuTracer::supported(&device));
        let err = crate::gpu_trace::GpuTracer::new(&device).err().expect("the tracer needs compute shaders");
        assert!(err.contains("compute shaders"), "{err}");
        let flags = adapter.get_downlevel_capabilities().flags;
        let reason = crate::gpu_bake::unsupported_adapter(wgpu::DeviceType::IntegratedGpu, flags, &adapter.limits());
        assert!(reason.is_some_and(|r| r.contains("compute")), "{reason:?}");
    }
}
