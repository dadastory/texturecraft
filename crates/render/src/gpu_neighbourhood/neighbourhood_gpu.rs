use super::{
    APPLY_WORKGROUP, BOX_PASSES, BUDGET, Budget, BudgetGuard, LINE_WORKGROUP, NeighbourhoodFilter, NeighbourhoodRegion, Params, Zeroable, box_family, gather,
};
use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;

#[derive(Clone)]
pub(crate) struct NeighbourhoodGpu {
    pub(super) box_blur: wgpu::ComputePipeline,
    pub(super) apply: wgpu::ComputePipeline,
    pub(super) cell_average: wgpu::ComputePipeline,
    pub(super) cell_interpolate: wgpu::ComputePipeline,
    pub(super) copy: wgpu::ComputePipeline,
    // The packages' own passes (distance transforms, structure tensors, reductions)
    pub(super) box_family: box_family::Pipelines,
    pub(super) gather: gather::Pipelines,
}

impl NeighbourhoodGpu {
    /// [`NeighbourhoodGpu::new`], or when `shared` (on the device tests share,
    /// [`crate::headless::Headless::for_tests`]) one set of kernels for all of them, compiled once.
    pub(crate) fn for_device(device: &wgpu::Device, shared: bool) -> Self {
        #[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
        if shared {
            static SHARED: std::sync::OnceLock<NeighbourhoodGpu> = std::sync::OnceLock::new();
            return SHARED.get_or_init(|| Self::new(device, None)).clone();
        }

        #[cfg(not(all(any(test, feature = "test-support"), not(target_arch = "wasm32"))))]
        let _ = shared;
        Self::new(device, None)
    }

    /// The neighbourhood shader with the packages' files.
    pub(crate) fn source() -> String {
        [include_str!("../shaders/noise.wgsl"), include_str!("../shaders/neighbourhood.wgsl"), box_family::WGSL, gather::WGSL].join("\n")
    }

    /// The entry points of the built-in passes (the packages add theirs in their `Pipelines`).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) const ENTRY_POINTS: [&str; 5] = ["box_blur", "apply_neighbourhood", "average_cells", "interpolate_cells", "copy_field"];

    pub(crate) fn new(device: &wgpu::Device, cache: Option<&wgpu::PipelineCache>) -> Self {
        const SHADER_FAMILY: &str = "tc_neighbourhood";
        let module =
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(SHADER_FAMILY), source: wgpu::ShaderSource::Wgsl(Self::source().into()) });
        let pipeline = |entry: &'static str| {
            device.cached_compute_variant(
                wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache,
                },
                SHADER_FAMILY,
            )
        };
        Self {
            box_blur: pipeline("box_blur"),
            apply: pipeline("apply_neighbourhood"),
            cell_average: pipeline("average_cells"),
            cell_interpolate: pipeline("interpolate_cells"),
            copy: pipeline("copy_field"),
            box_family: box_family::Pipelines::new(&pipeline),
            gather: gather::Pipelines::new(&pipeline),
        }
    }

    pub(crate) fn encode_cells(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        region: NeighbourhoodRegion,
        cell: u32,
    ) {
        let [left, top, width, height] = region.rect;

        // The field's origin is i32 bits and lies below zero in a program with a wrapping stage
        let cells_across = |origin: u32, size: u32| {
            let (origin, cell) = (i64::from(origin as i32), i64::from(cell.max(1)));
            ((origin + i64::from(size) + cell - 1).div_euclid(cell) - origin.div_euclid(cell)) as u32
        };
        let cells = [cells_across(left, width), cells_across(top, height)];
        let params = Params {
            rect: region.rect,
            buffers: [region.original, region.blur[0], region.output, 0],
            mode: [cell, 0, 0, 0],
            field_layout: region.field_layout([0; 2]),
            bounds: region.bounds,
            ..Params::zeroed()
        };
        Self::run(&self.cell_average, device, encoder, scratch, &params, cells.map(|side| side.div_ceil(APPLY_WORKGROUP)));
        Self::run(&self.cell_interpolate, device, encoder, scratch, &params, [width.div_ceil(APPLY_WORKGROUP), height.div_ceil(APPLY_WORKGROUP)]);
    }

    /// Copy `size` texels of the field at word `field` (`field_width` texels wide), from field
    /// texel `from`, into rows `row..` of the whole-set result at word `result` (`result_width`
    /// texels wide).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_copy(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        (field, field_width, from): (u32, u32, [u32; 2]),
        (result, result_width, row): (u32, u32, u32),
        size: [u32; 2],
        field_words: u32,
    ) {
        let params = Params {
            rect: [from[0], from[1], field_width, 0],
            buffers: [field, 0, result, 0],
            mode: [result_width, size[0], size[1], row],
            field_layout: [field_words, 0, 0, 0],
            ..Params::zeroed()
        };
        Self::run(&self.copy, device, encoder, scratch, &params, [size[0].div_ceil(APPLY_WORKGROUP), size[1].div_ceil(APPLY_WORKGROUP)]);
    }

    /// Run the kernels encoded until the guard drops under a work budget: an apply pass (the
    /// gathers' heavy part) whose texels times `work_per_texel` exceed `limit` is dispatched in
    /// row chunks, each submitted on its own (the whole-set pre-pass, whose fields span the set).
    /// The packages' own passes run whole.
    pub(crate) fn budget(&self, queue: &wgpu::Queue, work_per_texel: u64, limit: u64) -> BudgetGuard {
        BUDGET.set(Some(Budget {
            queue: queue.clone(),
            apply: std::ptr::from_ref(&self.apply) as usize,
            box_blur: std::ptr::from_ref(&self.box_blur) as usize,
            work_per_texel,
            limit,
        }));
        BudgetGuard
    }

    pub(super) fn run(
        pipeline: &wgpu::ComputePipeline,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        params: &Params,
        groups: [u32; 2],
    ) {
        // The chunk origin selects rows for apply workgroups and lines for box passes
        let address = std::ptr::from_ref(pipeline) as usize;
        let budget = BUDGET.with_borrow(|budget| {
            budget
                .as_ref()
                .filter(|budget| budget.apply == address || budget.box_blur == address)
                .map(|budget| (budget.queue.clone(), budget.work_per_texel, budget.limit, budget.box_blur == address))
        });
        if let Some((queue, work_per_texel, limit, lines)) = budget {
            let (axis, step, group_work) = if lines {
                let length = if params.buffers[3] != 0 { params.rect[3] } else { params.rect[2] };
                (0, LINE_WORKGROUP, u64::from(LINE_WORKGROUP) * u64::from(length))
            } else {
                (1, APPLY_WORKGROUP, u64::from(groups[0]) * u64::from(APPLY_WORKGROUP * APPLY_WORKGROUP))
            };
            let per_chunk = (limit / (group_work * work_per_texel.max(1)).max(1)).clamp(1, u64::from(groups[axis].max(1))) as u32;
            if per_chunk < groups[axis] {
                let mut first = 0;
                while first < groups[axis] {
                    let count = per_chunk.min(groups[axis] - first);
                    let mut chunk = *params;
                    chunk.stage[2] = first * step;
                    let mut split = groups;
                    split[axis] = count;
                    Self::dispatch(pipeline, device, encoder, scratch, &chunk, split);
                    first += count;
                    let finished =
                        std::mem::replace(encoder, device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_neighbourhood") }));
                    queue.submit([finished.finish()]);
                }
                return;
            }
        }
        Self::dispatch(pipeline, device, encoder, scratch, params, groups);
    }

    pub(super) fn dispatch(
        pipeline: &wgpu::ComputePipeline,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        params: &Params,
        groups: [u32; 2],
    ) {
        let uniform = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_neighbourhood_params"),
            contents: bytemuck::bytes_of(params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_neighbourhood_inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: scratch.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], 1);
    }

    pub(crate) fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        region: NeighbourhoodRegion,
        filter: NeighbourhoodFilter,
    ) {
        let [_, _, width, height] = region.rect;
        if width == 0 || height == 0 {
            return;
        }

        // A package encodes its kinds itself when they need passes of their own
        if (filter.kind.box_family() && box_family::encode((self, &self.box_family), device, encoder, scratch, region, filter))
            || (filter.kind.gather() && gather::encode((self, &self.gather), device, encoder, scratch, region, filter))
        {
            return;
        }

        let mut run = |pipeline: &wgpu::ComputePipeline, buffers: [u32; 4], first_box: bool, groups: [u32; 2]| {
            let params = Params {
                rect: region.rect,
                buffers,
                mode: [filter.radius, filter.kind.0, filter.seed, u32::from(first_box)],
                weights: [filter.opacity, filter.amount, filter.frequency, filter.middle],
                direction: [filter.direction[0], filter.direction[1], 0.0, 0.0],
                field_layout: region.field_layout(filter.words),
                extra: filter.extra,
                stage: [filter.context, u32::from(region.wrap), 0, 0],
                bounds: region.bounds,
            };
            Self::run(pipeline, device, encoder, scratch, &params, groups);
        };
        let mut source = region.original;
        if filter.uses_box() {
            for step in 0..2 * BOX_PASSES {
                let vertical = step >= BOX_PASSES;
                let groups = super::box_groups(width, height, vertical, filter.radius);
                let target = region.blur[step % 2];
                run(&self.box_blur, [region.original, source, target, u32::from(vertical)], step == 0, groups);
                source = target;
            }
        }
        run(&self.apply, [region.original, source, region.output, 0], false, [width.div_ceil(APPLY_WORKGROUP), height.div_ceil(APPLY_WORKGROUP)]);
    }
}
