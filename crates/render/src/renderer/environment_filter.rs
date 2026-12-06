use super::{ENV_LEVELS, PreparedEnvironment, Tex};
use crate::cached_pipelines::CachedPipelines as _;
use crate::ibl::{self, EnvImage};
use rayon::prelude::*;
use std::sync::{Arc, OnceLock};
use texturecraft_compose::ImageRes;

#[derive(Clone, Default)]
pub struct EnvironmentFilter {
    pipeline: Arc<OnceLock<(wgpu::ComputePipeline, wgpu::ComputePipeline)>>,
}

// Width and height of both compute entries in environment_filter.wgsl
const WORKGROUP_SIDE: u32 = 8;

impl EnvironmentFilter {
    /// Prepare a replacement on the viewport's existing device. A cancelled result is disposable.
    pub fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        image: Option<&ImageRes>,
        use_compute: bool,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Option<PreparedEnvironment> {
        let imported = image.and_then(|i| EnvImage::from_rgba(i.width, i.height, &i.rgba, i.srgb));
        let is_imported = imported.is_some();
        let image = imported.unwrap_or_else(|| ibl::environment(name, texturecraft_compose::environment_sky::VIEWPORT_WIDTH));
        if cancelled() {
            return None;
        }

        let size = (image.width, image.height);
        let irradiance = ibl::sh9(&image);
        if cancelled() {
            return None;
        }

        if is_imported && use_compute && Self::supports(device) {
            match self.on_gpu(device, queue, &image) {
                Ok(texture) => {
                    return Some(PreparedEnvironment {
                        texture,
                        irradiance,
                        name: name.into(),
                        imported: is_imported,
                        #[cfg(test)]
                        computed: true,
                    });
                }
                Err(error) => log::warn!("Environment lighting uses the CPU after a GPU refusal: {error}"),
            }
        }
        let pyramid = ibl::filter_pyramid(&image);
        let levels = ibl::filter_levels(image, &pyramid, ENV_LEVELS, &cancelled)?;
        drop(pyramid);
        let texture = Tex::environment(device, size.0, size.1);
        for (level, image) in levels.iter().enumerate() {
            if cancelled() {
                return None;
            }

            upload(queue, &texture.texture, level as u32, image);
        }
        queue.submit([]);
        Some(PreparedEnvironment {
            texture,
            irradiance,
            name: name.into(),
            imported: is_imported,
            #[cfg(test)]
            computed: false,
        })
    }

    /// Small imports use CPU preparation without creating a lighting pipeline.
    pub fn prefer_compute(&self, image: Option<&ImageRes>) -> bool {
        // The first filter also pays for pipeline creation
        const FIRST_FILTER_MIN_TEXELS: u64 = 512 * 256;
        const WARM_FILTER_MIN_TEXELS: u64 = 128 * 64;
        let minimum = if self.pipeline.get().is_some() { WARM_FILTER_MIN_TEXELS } else { FIRST_FILTER_MIN_TEXELS };
        image.is_some_and(|i| u64::from(i.width) * u64::from(i.height) >= minimum)
    }

    fn supports(device: &wgpu::Device) -> bool {
        let limits = device.limits();
        !cfg!(target_arch = "wasm32")
            && device.adapter_info().device_type != wgpu::DeviceType::Cpu
            && limits.max_compute_workgroup_size_x >= WORKGROUP_SIDE
            && limits.max_compute_workgroup_size_y >= WORKGROUP_SIDE
            && limits.max_compute_invocations_per_workgroup >= WORKGROUP_SIDE * WORKGROUP_SIDE
            && limits.max_storage_textures_per_shader_stage > 0
    }

    fn on_gpu(&self, device: &wgpu::Device, queue: &wgpu::Queue, image: &EnvImage) -> Result<Tex, String> {
        let pyramid_levels = ibl::pyramid_levels(image.width);
        let (pipeline, reduce) = match self.pipeline.get() {
            Some(pipelines) => pipelines,
            None => {
                let built = crate::gpu_trace::scoped(device, "environment filter pipeline", || {
                    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("tc_environment_filter"),
                        source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/environment_filter.wgsl").into()),
                    });
                    let pipeline = |entry| {
                        device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                            label: Some("tc_environment_filter"),
                            layout: None,
                            module: &module,
                            entry_point: Some(entry),
                            compilation_options: Default::default(),
                            cache: None,
                        })
                    };
                    (pipeline("main"), pipeline("build_pyramid"))
                })?;
                self.pipeline.get_or_init(|| built)
            }
        };
        crate::gpu_trace::scoped(device, "environment filter", || {
            let input = Tex::with_usage(
                device,
                "tc_environment_pyramid",
                image.width,
                image.height,
                wgpu::TextureFormat::Rgba16Float,
                pyramid_levels as u32,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            );
            let output = Tex::with_usage(
                device,
                "tc_environment",
                image.width,
                image.height,
                wgpu::TextureFormat::Rgba16Float,
                ENV_LEVELS,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            );
            upload(queue, &output.texture, 0, image);
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let layout = pipeline.get_bind_group_layout(0);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_environment_filter") });
            let view = |texture: &wgpu::Texture, level, usage| {
                texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: level, mip_level_count: Some(1), usage: Some(usage), ..Default::default() })
            };
            let reduce_layout = reduce.get_bind_group_layout(0);
            for level in 0..pyramid_levels as u32 {
                let previous = if level == 0 { &output.texture } else { &input.texture };
                let source = view(previous, level.saturating_sub(1), wgpu::TextureUsages::TEXTURE_BINDING);
                let target = view(&input.texture, level, wgpu::TextureUsages::STORAGE_BINDING);
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("tc_environment_pyramid"),
                    layout: &reduce_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&target) },
                    ],
                });
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_environment_pyramid"), timestamp_writes: None });
                pass.set_pipeline(reduce);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups((image.width >> level).max(1).div_ceil(WORKGROUP_SIDE), (image.height >> level).max(1).div_ceil(WORKGROUP_SIDE), 1);
            }
            for level in 1..ENV_LEVELS {
                let mut taps = ibl::filter_taps(level as f32 / (ENV_LEVELS - 1) as f32, (image.width, image.height), pyramid_levels);
                taps.resize(ibl::PREFILTER_SAMPLES as usize, [0.0; 4]);
                let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("tc_environment_taps"),
                    size: std::mem::size_of_val(taps.as_slice()) as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&uniforms, 0, bytemuck::cast_slice(&taps));
                let target = view(&output.texture, level, wgpu::TextureUsages::STORAGE_BINDING);
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("tc_environment_filter"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&input.view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&target) },
                        wgpu::BindGroupEntry { binding: 3, resource: uniforms.as_entire_binding() },
                    ],
                });
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_environment_filter"), timestamp_writes: None });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups((image.width >> level).max(1).div_ceil(WORKGROUP_SIDE), (image.height >> level).max(1).div_ceil(WORKGROUP_SIDE), 1);
            }
            queue.submit([encoder.finish()]);
            output
        })
    }
}

fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture, level: u32, image: &EnvImage) {
    // Bound host staging per write, including a large imported sharp level
    const UPLOAD_BYTES: usize = 1024 * 1024;
    let rows_per_chunk = (UPLOAD_BYTES / (image.width as usize * size_of::<[u16; 4]>())).max(1);
    let mut rgba = Vec::new();
    for (i, rows) in image.data.chunks(rows_per_chunk * image.width as usize).enumerate() {
        rows.par_iter().map(|c| [c[0], c[1], c[2], 1.0].map(|v| half::f16::from_f32(v).to_bits().to_le())).collect_into_vec(&mut rgba);
        let height = (rows.len() / image.width as usize) as u32;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d { x: 0, y: (i * rows_per_chunk) as u32, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&rgba),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(image.width * 8), rows_per_image: Some(height) },
            wgpu::Extent3d { width: image.width, height, depth_or_array_layers: 1 },
        );
        if height as usize == rows_per_chunk {
            queue.submit([]);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{headless::Headless, readback::Readback};
    use std::time::Instant;

    fn fixture(width: u32) -> ImageRes {
        let mut sky = ibl::environment("Sunset", width);

        // HDR highlights at the longitude seam and poles exercise clamping and wrap
        sky.data[0] = [240.0, 105.0, 8.0];
        let last = sky.data.len() - 1;
        sky.data[last] = [32.0, 80.0, 190.0];
        ImageRes::new(sky.width, sky.height, sky.data.into_iter().map(|[r, g, b]| [r, g, b, 1.0]).collect(), false)
    }

    #[test]
    fn filtered_gpu_mips_follow_the_cpu_at_the_seam_and_poles() {
        // Allow half-float filtering error in dark texels and proportionally brighter HDR texels
        const ABSOLUTE_TOLERANCE: f32 = 0.025;
        const RELATIVE_TOLERANCE: f32 = 0.015;
        let Some(h) = Headless::for_required_tests() else { return };
        if !EnvironmentFilter::supports(&h.device) {
            return;
        }

        let resource = fixture(512);
        let image = EnvImage::from_rgba(resource.width, resource.height, &resource.rgba, false).unwrap();
        let expected_sh = ibl::sh9(&image);
        let expected = ibl::prefilter_owned(image, ENV_LEVELS);

        let filter = h.renderer.environment_filter();
        let light = filter.prepare(&h.device, &h.queue, "test", Some(&resource), true, || false).unwrap();

        assert!(light.computed, "hardware comparison requires the compute route");
        assert_eq!(expected_sh, light.irradiance);
        for (level, reference) in expected.iter().enumerate() {
            let (w, hgt, bytes) = Readback::blocking_level(&h.device, &h.queue, &light.texture.texture, level as u32).unwrap();
            assert_eq!((w, hgt), (reference.width, reference.height));
            for (pixel, rgb) in bytes.as_chunks::<8>().0.iter().zip(&reference.data) {
                for (component, &want) in pixel.as_chunks::<2>().0.iter().zip(rgb) {
                    let got = half::f16::from_le_bytes(*component).to_f32();
                    let target = half::f16::from_f32(want).to_f32();
                    if level == 0 {
                        assert_eq!(got, target);
                    } else {
                        assert!((got - target).abs() <= ABSOLUTE_TOLERANCE + RELATIVE_TOLERANCE * target.abs(), "mip {level}: {got} vs {target}");
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "release environment preparation benchmark with GPU synchronization"]
    fn bench_lighting_routes() {
        let h = Headless::for_tests().unwrap();
        for size in [128, 256, 512, 1024, 2048] {
            let resource = fixture(size);
            for (route, cold) in [("cpu", true), ("gpu", true), ("gpu", false)] {
                let filter = if cold { EnvironmentFilter::default() } else { h.renderer.environment_filter() };
                if route == "gpu" && !cold {
                    let _ = filter.prepare(&h.device, &h.queue, "warm", Some(&resource), true, || false);
                    h.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                }
                let started = Instant::now();
                let light = filter.prepare(&h.device, &h.queue, "timed", Some(&resource), route == "gpu", || false).unwrap();
                h.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                println!(
                    "lighting width={size} requested={route} fresh_pipeline={cold} computed={} ms={:.3}",
                    light.computed,
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
    }
}
