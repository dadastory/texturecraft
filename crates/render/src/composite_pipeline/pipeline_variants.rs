use super::pipeline_slot::PipelineSlot;

#[derive(Default)]
pub(super) struct PipelineVariants {
    pub(super) module: std::sync::Arc<std::sync::Mutex<Option<wgpu::ShaderModule>>>,
    pub(super) render: [Option<PipelineSlot>; 2],
    pub(super) prepare: [Option<PipelineSlot>; 2],
}

pub(super) fn shared_shader(
    module: &std::sync::Mutex<Option<wgpu::ShaderModule>>,
    device: &wgpu::Device,
    create: impl FnOnce() -> wgpu::ShaderModule,
) -> Result<wgpu::ShaderModule, String> {
    let mut saved = module.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(shader) = saved.as_ref() {
        return Ok(shader.clone());
    }

    // Sibling variants can use the module as soon as this lock is released
    #[cfg(not(target_arch = "wasm32"))]
    let shader = crate::gpu_trace::scoped(device, "GPU composite shader", create)?;
    #[cfg(target_arch = "wasm32")]
    let shader = {
        let _ = device;
        create()
    };
    *saved = Some(shader.clone());
    Ok(shader)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_sibling_pipeline_can_retry_after_shared_shader_creation_fails() {
        let Some(gpu) = crate::headless::Headless::for_required_tests() else { return };
        let module = std::sync::Mutex::default();
        let compile = |source| {
            crate::gpu_trace::compile_checked(&gpu.device, "test composite", || {
                let shader = shared_shader(&module, &gpu.device, || {
                    gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: None,
                        source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(source)),
                    })
                })?;
                Ok(gpu.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: None,
                    layout: None,
                    module: &shader,
                    entry_point: Some("compose"),
                    compilation_options: Default::default(),
                    cache: None,
                }))
            })
            .and_then(|result: Result<_, String>| result)
        };

        assert!(compile("invalid shader").is_err());
        assert!(compile("@compute @workgroup_size(1) fn compose() {}").is_ok(), "the sibling used a failed shader module");
    }
}
