use super::{BOX_PASSES, CurvatureInput, CurvatureLevels, LINE_WORKGROUP, Params, TILE_WORKGROUP, entry, inside_weights, plan_atlas, storage, texture};
use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;

pub(crate) struct CurvatureGpu {
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) empty: wgpu::Buffer,
    pub(super) scan_rows: wgpu::ComputePipeline,
    pub(super) scan_columns: wgpu::ComputePipeline,
    pub(super) pad: wgpu::ComputePipeline,
    pub(super) blur: wgpu::ComputePipeline,
    pub(super) coarsen: wgpu::ComputePipeline,
}

impl CurvatureGpu {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let uint_image =
            wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tc_curvature_inputs"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, uint_image),
                entry(
                    2,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                storage(3, true),
                entry(4, uint_image),
                storage(5, true),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tc_curvature_pipeline"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::include_wgsl!("../shaders/curvature_sizes.wgsl"));
        let pipeline = |name| {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let empty =
            device.buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("tc_curvature_empty"), contents: &[0; 4], usage: wgpu::BufferUsages::STORAGE });
        Self {
            layout,
            empty,
            scan_rows: pipeline("scan_rows"),
            scan_columns: pipeline("scan_columns"),
            pad: pipeline("pad_curvature"),
            blur: pipeline("blur_curvature"),
            coarsen: pipeline("coarsen_curvature"),
        }
    }

    pub(crate) fn build(&self, device: &wgpu::Device, queue: &wgpu::Queue, input: CurvatureInput<'_>) -> Result<CurvatureLevels, String> {
        let [width, height] = input.bake_size;
        let [working_width, working_height] = input.working_size;
        let dimensions = [width, height, working_width, working_height];
        let limits = device.limits();
        if !input.needed.contains(&true) {
            return Ok(CurvatureLevels::empty(device));
        }

        if dimensions.contains(&0) || width.max(height) > limits.max_texture_dimension_2d {
            return Err("Curvature bake dimensions do not fit the GPU.".into());
        }

        let coverage_bytes = u64::from(working_width.div_ceil(32)) * u64::from(working_height) * 4;
        if input.coverage.is_some_and(|coverage| coverage.size() < coverage_bytes) {
            return Err("The curvature UV coverage does not match its working size.".into());
        }

        let block = [input.block[0].clamp(1, width), input.block[1].clamp(1, height)];
        let columns = if input.scales.1.is_empty() { 0 } else { width.div_ceil(block[0]) };
        let block_words = [block[0], block[1], input.scales.0, columns];
        let (extent, layout, levels) = plan_atlas(input.bake_size, block, input.needed, limits.max_texture_dimension_2d)
            .ok_or("Curvature detail sizes do not fit the GPU texture dimensions.")?;
        crate::gpu_trace::scoped(device, "GPU curvature detail", || {
            let result = CurvatureLevels::new(device, extent, &layout);
            let first = texture(device, "tc_curvature_first", input.bake_size);
            let second = texture(device, "tc_curvature_second", input.bake_size);
            let third = input.coverage.map(|_| texture(device, "tc_curvature_padded_scratch", input.bake_size));
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_curvature") });
            let mut run = |pipeline: &wgpu::ComputePipeline,
                           (source, target): (&wgpu::TextureView, &wgpu::TextureView),
                           weights: &wgpu::Buffer,
                           mode: [u32; 4],
                           level: [u32; 4],
                           groups: [u32; 2]| {
                let uniform = device.buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tc_curvature_params"),
                    contents: bytemuck::bytes_of(&Params { dimensions, mode, level, block: block_words }),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("tc_curvature_stage"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(source) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(target) },
                        wgpu::BindGroupEntry { binding: 3, resource: input.coverage.unwrap_or(&self.empty).as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(input.baked) },
                        wgpu::BindGroupEntry { binding: 5, resource: weights.as_entire_binding() },
                    ],
                });
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            };

            // The coverage scan reads each block's tile scale where the edge weights go later
            let scales = (!input.scales.1.is_empty()).then(|| {
                device.buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tc_curvature_block_scales"),
                    contents: bytemuck::cast_slice(input.scales.1),
                    usage: wgpu::BufferUsages::STORAGE,
                })
            });
            let scales = scales.as_ref().unwrap_or(&self.empty);
            let (original, ping_pong, encoding) = if let Some(third) = &third {
                run(&self.scan_rows, (input.baked, &first), scales, [0; 4], [0; 4], [height.div_ceil(LINE_WORKGROUP), 1]);
                run(&self.scan_columns, (&first, &second), &self.empty, [0; 4], [0; 4], [width.div_ceil(LINE_WORKGROUP), 1]);
                run(&self.pad, (&second, &first), &self.empty, [0; 4], [0; 4], [width.div_ceil(TILE_WORKGROUP), height.div_ceil(TILE_WORKGROUP)]);
                (&first, [&second, third], 1)
            } else {
                (input.baked, [&first, &second], 2)
            };
            for level in levels {
                let mut source = original;
                for pass in 0..BOX_PASSES * 2 {
                    let vertical = pass >= BOX_PASSES;
                    let line_count = if vertical { width } else { height };
                    let destination = ping_pong[pass % 2];
                    run(
                        &self.blur,
                        (source, destination),
                        &self.empty,
                        [level.radius, 0, u32::from(vertical), if pass == 0 { encoding } else { 0 }],
                        [0; 4],
                        [line_count.div_ceil(LINE_WORKGROUP), 1],
                    );
                    source = destination;
                }

                // Each block is blurred alone, so its edges lose support at its own sides
                let block_weights =
                    |length: u32, side: u32| (0..length).step_by(side as usize).flat_map(move |start| inside_weights(side.min(length - start), level.radius));
                let weights: Vec<_> = block_weights(width, block[0]).chain(block_weights(height, block[1])).collect();
                let weights = device.buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tc_curvature_edge_weights"),
                    contents: bytemuck::cast_slice(&weights),
                    usage: wgpu::BufferUsages::STORAGE,
                });
                run(
                    &self.coarsen,
                    (source, &result.image),
                    &weights,
                    [0, level.step, 0, 0],
                    level.rect,
                    [level.rect[2].div_ceil(TILE_WORKGROUP), level.rect[3].div_ceil(TILE_WORKGROUP)],
                );
            }
            queue.submit([encoder.finish()]);
            result
        })
    }
}
