//! The projector depth grid rasterized on the GPU (shaders/projector_depth.wgsl), from the CPU
//! raster's own setup (`GridSetup`) and to its rules, on every cell of the grid: no coarser grid
//! for a mesh whose triangles cover many cells.

use crate::buffer_init::BufferInit as _;
use crate::cached_pipelines::CachedPipelines as _;
use texturecraft_compose::projector_depth::{EDGE_TOLERANCE, MAX_SLOPE, MIN_SCREEN_AREA};

use super::GridJob;

/// Invocations per workgroup (`@workgroup_size` in projector_depth.wgsl)
const WORKGROUP: u32 = 64;

/// Invocations per dispatch row: WebGPU allows 65535 workgroups along one dimension
const ROW_STRIDE: u32 = 65_535 * WORKGROUP;

// Bound nested raster loops so drivers with an iteration limit finish every row
const MAX_CELLS_PER_INVOCATION: u32 = 32_768;

/// The compiled passes of projector_depth.wgsl
#[derive(Clone)]
pub(crate) struct GpuProjectorDepth {
    layout: wgpu::BindGroupLayout,
    clear: wgpu::ComputePipeline,
    nearness: wgpu::ComputePipeline,
    nearest: wgpu::ComputePipeline,
    write: wgpu::ComputePipeline,
}

impl GpuProjectorDepth {
    /// The passes, or the device's error compiling them
    pub(crate) fn new(device: &wgpu::Device) -> Result<Self, String> {
        crate::gpu_trace::scoped(device, "GPU projector depth pipelines", || Self::compile(device))
    }

    fn compile(device: &wgpu::Device) -> Self {
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tc_projector_depth"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(4, false),
                storage(5, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tc_projector_depth"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_projector_depth"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/projector_depth.wgsl").into()),
        });
        let pipeline = |entry: &str| {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some("tc_projector_depth"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self { clear: pipeline("clear"), nearness: pipeline("nearest_nearness"), nearest: pipeline("nearest_triangle"), write: pipeline("write_cells"), layout }
    }

    /// Rasterize `job` and copy its plane (per cell its nearness and slope across and up, row by
    /// row) into `texture` at `origin` (x, y, layer).
    pub(crate) fn raster_into(
        &self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        job: &GridJob,
        texture: &wgpu::Texture,
        origin: [u32; 3],
    ) -> Result<(), String> {
        // A limit is a refusal (the CPU composites the set), not a device error
        let limits = device.limits();
        let binding = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        let largest = [job.corners.len() * 16, job.triangles.len() * 16, job.row_words() as usize * job.side as usize * 4].into_iter().max().unwrap_or(0);
        if largest as u64 > binding {
            return Err("The mesh's projector depth grid exceeds this GPU's buffer limit.".into());
        }

        crate::gpu_trace::scoped(device, "GPU projector depth", || {
            let (mut encoder, front) = self.encode(device, job);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &front,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(job.row_words() * 4), rows_per_image: None },
                },
                wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x: origin[0], y: origin[1], z: origin[2] }, ..texture.as_image_copy() },
                wgpu::Extent3d { width: job.side * 3, height: job.side, depth_or_array_layers: 1 },
            );
            queue.submit([encoder.finish()]);
        })
    }

    /// The passes of `job` into a new encoder, and the buffer they write the plane to
    fn encode(&self, device: &wgpu::Device, job: &GridJob) -> (wgpu::CommandEncoder, wgpu::Buffer) {
        let cells = u64::from(job.side) * u64::from(job.side);
        let rows_per_invocation = (MAX_CELLS_PER_INVOCATION / job.side.max(1)).max(1);
        let raster_slices = job.side.div_ceil(rows_per_invocation).max(1);
        let params: [u32; 12] = [
            job.origin.x.to_bits(),
            job.origin.y.to_bits(),
            job.cell.x.to_bits(),
            job.cell.y.to_bits(),
            job.side,
            job.triangles.len() as u32,
            ROW_STRIDE,
            job.row_words(),
            MAX_SLOPE.to_bits(),
            MIN_SCREEN_AREA.to_bits(),
            EDGE_TOLERANCE.to_bits(),
            rows_per_invocation,
        ];
        let init = |label: &str, contents: &[u8]| {
            // A binding needs at least one element
            let contents = if contents.is_empty() { &[0; 16][..] } else { contents };
            device.buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage: wgpu::BufferUsages::STORAGE })
        };
        let scratch = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(4),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let uniform = device.buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tc_projector_depth_params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let corners = init("tc_projector_depth_corners", bytemuck::cast_slice(&job.corners));
        let triangles = init("tc_projector_depth_triangles", bytemuck::cast_slice(&job.triangles));
        let nearness = scratch("tc_projector_depth_nearness", cells * 4);
        let nearest = scratch("tc_projector_depth_nearest", cells * 4);
        let front = scratch("tc_projector_depth_front", u64::from(job.row_words()) * u64::from(job.side) * 4);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_projector_depth"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: corners.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: triangles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: nearness.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: nearest.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: front.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_projector_depth") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_projector_depth"), timestamp_writes: None });
            pass.set_bind_group(0, &bind, &[]);
            let mut dispatch = |pipeline: &wgpu::ComputePipeline, invocations: u64, slices: u32| {
                let groups = invocations.div_ceil(u64::from(WORKGROUP)).max(1);
                let row = u64::from(ROW_STRIDE / WORKGROUP);
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(groups.min(row) as u32, groups.div_ceil(row) as u32, slices);
            };
            dispatch(&self.clear, cells, 1);
            dispatch(&self.nearness, job.triangles.len() as u64, raster_slices);
            dispatch(&self.nearest, job.triangles.len() as u64, raster_slices);
            dispatch(&self.write, cells, 1);
        }
        (encoder, front)
    }

    /// Read the plane after copying it into a nonzero origin as the atlas does
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn read(&self, (device, queue): (&wgpu::Device, &wgpu::Queue), job: &GridJob) -> Result<Vec<f32>, String> {
        let width = job.side * 3;
        let origin = [1, 1, 0];
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tc_projector_depth_staging"),
            size: wgpu::Extent3d { width: origin[0] + width, height: origin[1] + job.side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.raster_into((device, queue), job, &atlas, origin)?;

        let (atlas_width, _, bytes) = crate::readback::Readback::blocking(device, queue, &atlas).ok_or("projector atlas readback failed")?;
        Ok(bytes
            .chunks_exact(atlas_width as usize * 4)
            .skip(origin[1] as usize)
            .flat_map(|row| row.as_chunks::<4>().0.iter().skip(origin[0] as usize).map(|&word| f32::from_le_bytes(word)))
            .collect())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;

    use texturecraft_compose::projector_depth::{GRID_SIDE, ProjectorDepth};
    use texturecraft_compose::projector_view::ProjectorView;
    use texturecraft_core::{Projection, Projector, UvTransform};
    use texturecraft_geom::{Mesh, glam::Vec3};

    use super::*;
    use crate::headless::Headless;

    /// `count` tilted squares stacked along +Z, each covering most of the view
    fn stacked_squares(count: usize) -> Mesh {
        let mut mesh = Mesh::default();
        for index in 0..count {
            let (z, left) = (index as f32 * 0.003, -1.0 + index as f32 * 0.002);
            let first = mesh.positions.len() as u32;
            mesh.positions.extend([
                Vec3::new(left, -1.0, z + 0.1 * left),
                Vec3::new(1.0, -1.0, z + 0.1),
                Vec3::new(1.0, 1.0, z + 0.1 + 0.05),
                Vec3::new(left, 1.0, z + 0.1 * left + 0.05),
            ]);
            mesh.indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
        mesh
    }

    /// The GPU and the CPU raster keep the full grid for a mesh of many large overlapping
    /// triangles, and each GPU cell holds what the CPU raster finds
    #[test]
    fn the_gpu_grid_keeps_full_resolution_and_matches_the_cpu_raster() {
        let Some(gpu) = Headless::for_required_tests() else { return };
        let mesh = Arc::new(stacked_squares(300));
        let projection =
            Projection::Planar { scale: 1.0, axis: 2, offset: [0.0; 3], uv: UvTransform::default(), projector: Projector::depth_culled(), placed: None };
        let view = ProjectorView::of(&projection, mesh.bounds()).unwrap();

        let grids = super::super::depth_grids(&mesh, mesh.bounds(), &[(projection, None)]);
        let grid = grids[0].as_ref().unwrap()[0].clone().unwrap();
        assert_eq!(grid.side as usize, GRID_SIDE, "the GPU route keeps the full grid");

        let passes = GpuProjectorDepth::new(&gpu.device).unwrap();
        let actual = passes.read((&gpu.device, &gpu.queue), &grid.pack().unwrap()).unwrap();
        let cpu = ProjectorDepth::build(view, &mesh).unwrap();
        let expected = cpu.grid();
        assert_eq!(expected.grid_side, GRID_SIDE, "the CPU raster keeps the full grid");
        let directory = grid.entry(0);
        assert_eq!(
            directory[1..7],
            [
                expected.origin.x.to_bits(),
                expected.origin.y.to_bits(),
                expected.cell.x.to_bits(),
                expected.cell.y.to_bits(),
                GRID_SIDE as u32,
                expected.nearness_unit.to_bits()
            ]
        );
        assert_eq!(actual.len(), expected.front.len() * 3);
        let close = |gpu: f32, cpu: f32| if cpu.is_finite() { (gpu - cpu).abs() <= 1e-4 * (1.0 + cpu.abs()) } else { gpu == cpu };
        let compared = actual.as_chunks::<3>().0.iter().zip(expected.front);
        let missing = compared.clone().filter(|(gpu, cpu)| !gpu[0].is_finite() && cpu[0].is_finite()).count();
        let differing = compared.filter(|(gpu, cpu)| !gpu.iter().zip(cpu.iter()).all(|(&gpu, &cpu)| close(gpu, cpu))).count();
        let covered = expected.front.iter().filter(|cell| cell[0].is_finite()).count();

        assert!(covered > expected.front.len() / 2, "the squares cover the view");
        assert!(differing * 200 <= covered, "{differing} of {covered} cells differ, including {missing} missing GPU cells");
    }
}
