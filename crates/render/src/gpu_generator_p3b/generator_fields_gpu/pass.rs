use super::{
    BOX_CHUNK, BOX_PASSES, DISTANCE_REACH_MARGIN, FieldParams, FieldRequest, Kernels, LINE_WORKGROUP, MAX_DISTANCE_REACH, SCRATCH_PLANES, WORKGROUP, plane,
};
use crate::buffer_init::BufferInit as _;
use texturecraft_compose::field_recipe as recipe;
use texturecraft_core::KindControls;

/// One build's fixed inputs: the device, the shared bindings and the base uniform
pub(super) struct Pass<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) kernels: &'a Kernels,
    pub(super) surface_uv: &'a wgpu::TextureView,
    pub(super) corners: &'a wgpu::Buffer,
    pub(super) occlusion: &'a wgpu::TextureView,
    pub(super) blank: &'a wgpu::TextureView,
    /// Each block's tile scale row by row, the block side they are kept by and the grid's columns (BlockScales; empty when every tile fills its block)
    pub(super) scales: (&'a [f32], u32, u32),
    pub(super) block_scales: &'a wgpu::Buffer,
    /// Radius 0 for every block, for the passes that do not blur
    pub(super) no_radii: &'a wgpu::Buffer,
    pub(super) base: FieldParams,
}

impl Pass<'_> {
    pub(super) fn reserve_scratch_planes(&self, planes: &mut Vec<wgpu::TextureView>, count: usize) {
        let [width, height, ..] = self.base.size;
        planes.extend((planes.len()..count).map(|_| plane(self.device, "tc_generator_field_scratch", (width, height), 1).create_view(&Default::default())));
    }

    /// Workgroups covering every texel
    pub(super) fn texels(&self) -> (u32, u32) {
        (self.base.size[0].div_ceil(WORKGROUP), self.base.size[1].div_ceil(WORKGROUP))
    }

    /// The farthest any request reads the distances, in working texels, squared: UV Border
    /// Distance's reach and UV Checker's border (with its texel footprint) at the largest tile
    pub(super) fn distance_reach_squared(&self, requests: &[FieldRequest]) -> f32 {
        let [width, height, block_width, block_height] = self.base.size;
        let largest_tile = (0..height.div_ceil(block_height))
            .flat_map(|row| (0..width.div_ceil(block_width)).map(move |column| (column * block_width, row * block_height)))
            .map(|(left, top)| block_width as f32 * scale_at(self.scales, left, top))
            .fold(block_width as f32, f32::max);
        let reach = requests
            .iter()
            .map(|request| match &request.controls {
                KindControls::BorderDistance(border) => border.distance * recipe::REACH_PER_DISTANCE * largest_tile,
                KindControls::UvChecker(checker) => {
                    checker.border_width * recipe::BORDER_TEXELS_PER_WIDTH_2K * largest_tile / recipe::REFERENCE_TILE_TEXELS + 1.0
                }
                _ => 0.0,
            })
            .fold(0.0, f32::max);

        // A texel past the reach reads as just beyond it
        let reach = (reach.ceil() + DISTANCE_REACH_MARGIN).min(MAX_DISTANCE_REACH);
        reach * reach
    }

    /// Run `pipeline` reading `inputs` (unused ones blank) and the island table, writing `output`
    pub(super) fn run(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        params: &FieldParams,
        (inputs, islands): ([Option<&wgpu::TextureView>; 3], &wgpu::Buffer),
        output: &wgpu::TextureView,
        groups: (u32, u32),
    ) {
        self.run_with_radii(encoder, pipeline, params, (inputs, islands, self.no_radii), output, groups);
    }

    /// [`Self::run`] with each block's box radius in `radii`
    fn run_with_radii(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        params: &FieldParams,
        (inputs, islands, radii): ([Option<&wgpu::TextureView>; 3], &wgpu::Buffer, &wgpu::Buffer),
        output: &wgpu::TextureView,
        groups: (u32, u32),
    ) {
        let uniform = self.device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_generator_field_params"),
            contents: bytemuck::bytes_of(params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let input = |index: usize| wgpu::BindingResource::TextureView(inputs[index].unwrap_or(self.blank));
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_generator_field_pass"),
            layout: &self.kernels.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(self.surface_uv) },
                wgpu::BindGroupEntry { binding: 2, resource: self.corners.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: islands.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: input(0) },
                wgpu::BindGroupEntry { binding: 5, resource: input(1) },
                wgpu::BindGroupEntry { binding: 6, resource: input(2) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(output) },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(self.occlusion) },
                wgpu::BindGroupEntry { binding: 9, resource: self.block_scales.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 10, resource: radii.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(groups.0, groups.1, 1);
    }

    /// Three box passes of each block's radius in `radii` along the block's rows, then its columns (blur_blocks): `source` into `target` through `middle`
    pub(super) fn blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        islands: &wgpu::Buffer,
        radii: &wgpu::Buffer,
        (source, middle, target): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
    ) {
        let mut read = source;
        for pass in 0..2 * BOX_PASSES {
            let axis = u32::from(pass >= BOX_PASSES);

            // The first pass turns values into the CPU's fixed point, the last turns them back
            let params = FieldParams { words: [0, axis, u32::from(pass == 0), u32::from(pass == 2 * BOX_PASSES - 1)], ..self.base };
            let written = if pass % 2 == 0 { middle } else { target };
            let groups = box_workgroups(self.base.size, axis != 0) as u32;
            self.run_with_radii(encoder, &self.kernels.box_pass, &params, ([Some(read), None, None], islands, radii), written, (groups, 1));
            read = written;
        }
    }

    /// The blocks' radii as a buffer, None when no block blurs
    pub(super) fn radii_buffer(&self, radii: &[u32]) -> Option<wgpu::Buffer> {
        radii.iter().any(|&radius| radius > 0).then(|| crate::gpu_trace::buffer(self.device, "tc_generator_field_radii", bytemuck::cast_slice(radii)))
    }

    /// blur_over_cover: the values in plane `values` blurred over the covered texels by each
    /// block's radius in `radii`; the index of the plane holding the result (`values` itself
    /// when no block blurs)
    pub(super) fn blur_over_cover(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        islands: &wgpu::Buffer,
        radii: &[u32],
        planes: &mut Vec<wgpu::TextureView>,
        values: usize,
    ) -> usize {
        let Some(radii) = self.radii_buffer(radii) else { return values };

        self.reserve_scratch_planes(planes, SCRATCH_PLANES);
        let [sums, cover, blurred_cover, middle] = others(values);
        self.blur(encoder, islands, &radii, (&planes[values], &planes[middle], &planes[sums]));
        self.run(encoder, &self.kernels.cover, &self.base, ([None, None, None], islands), &planes[cover], self.texels());
        self.blur(encoder, islands, &radii, (&planes[cover], &planes[middle], &planes[blurred_cover]));
        let params = FieldParams { values: [[recipe::MIN_COVERAGE, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4]], ..self.base };
        let inputs = [Some(&planes[values]), Some(&planes[sums]), Some(&planes[blurred_cover])];
        self.run(encoder, &self.kernels.over_cover, &params, (inputs, islands), &planes[cover], self.texels());
        cover
    }
}

/// One box-pass invocation per [`BOX_CHUNK`] texels within a block's row or column
pub(super) fn box_workgroups([width, height, block_width, block_height]: [u32; 4], along_columns: bool) -> u64 {
    let (lines, segments, block_length) =
        if along_columns { (width, height.div_ceil(block_height), block_height) } else { (height, width.div_ceil(block_width), block_width) };
    (u64::from(lines) * u64::from(segments) * u64::from(block_length.div_ceil(BOX_CHUNK))).div_ceil(u64::from(LINE_WORKGROUP))
}

/// The UV tile scale at working texel (`x`, `y`), as in `BlockScales::at`
fn scale_at((scales, side, columns): (&[f32], u32, u32), x: u32, y: u32) -> f32 {
    if scales.is_empty() {
        return 1.0;
    }

    let column = x / side.max(1);
    let index = (y / side.max(1)) as usize * columns as usize + column as usize;
    if column >= columns { 1.0 } else { scales.get(index).copied().unwrap_or(1.0) }
}

/// Box radii for each working block, in the row order read by the shader
pub(super) fn block_radii(
    [width, height, block_width, block_height]: [u32; 4],
    scales: (&[f32], u32, u32),
    radius_of: impl Fn(f32) -> usize,
) -> impl Iterator<Item = u32> {
    (0..height.div_ceil(block_height))
        .flat_map(move |row| (0..width.div_ceil(block_width)).map(move |column| (column * block_width, row * block_height)))
        .map(move |(left, top)| radius_of(block_width as f32 * scale_at(scales, left, top)) as u32)
}

/// The scratch planes other than `plane`, in order
fn others(plane: usize) -> [usize; SCRATCH_PLANES - 1] {
    let mut others = [0; SCRATCH_PLANES - 1];
    for (slot, index) in others.iter_mut().zip((0..SCRATCH_PLANES).filter(|&index| index != plane)) {
        *slot = index;
    }
    others
}
