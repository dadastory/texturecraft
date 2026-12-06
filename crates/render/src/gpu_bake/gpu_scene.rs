use super::{BakeDevice, BatchBuffers, DispatchPass, Params, WORKGROUP, err};
use crate::gpu_trace::scoped;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use texturecraft_bake::{
    BakeError,
    tracing::{Hemisphere, Query, Ray, RayKind, RayScene},
};
use texturecraft_core::{AmbientOcclusionAttenuation, BackfaceMode};
use texturecraft_geom::{Hit, glam::Vec3};

/// Rays per dispatch: short dispatches keep slow GPUs clear of driver watchdogs.
const RAYS_PER_DISPATCH: usize = 1 << 24;
/// Reused transfer buffers stay small even when a caller submits millions of rays.
pub(super) const MAX_BATCH_ITEMS: usize = 65_536;
const NONE: u32 = u32::MAX;
const UNIFORM: u32 = 1;
const IGNORE_BACKFACE: u32 = 2;
const SAME_KEY: u32 = 4;
const GROUND_PLANE: u32 = 8;

/// The meshes of one bake on the GPU: every BVH in one node and one triangle buffer.
pub(super) struct GpuScene<'g> {
    pub(super) gpu: &'g BakeDevice,
    pub(super) cancel: Option<&'g AtomicBool>,
    pub(super) nodes: wgpu::Buffer,
    pub(super) tris: wgpu::Buffer,
    /// Root node of each mesh.
    pub(super) roots: Vec<u32>,
    /// Batch buffers, grown as needed and reused across batches.
    pub(super) buffers: Option<BatchBuffers>,
}

impl GpuScene<'_> {
    fn check_cancelled(&self) -> Result<(), BakeError> {
        if self.cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            return Err(BakeError::Cancelled);
        }

        Ok(())
    }

    fn root(&self, mesh: usize) -> Result<u32, BakeError> {
        self.roots.get(mesh).copied().ok_or_else(|| err(format!("no scene mesh {mesh}")))
    }

    fn batch_items(&self, input_bytes: usize, passes: usize) -> Result<usize, BakeError> {
        let row_bytes = input_bytes.max(passes.saturating_mul(size_of::<[u32; 4]>()));
        let limit = self.gpu.max_buffer() / row_bytes as u64;
        if limit == 0 {
            return Err(err("one query exceeds this GPU's buffer limit"));
        }

        Ok(limit.min(MAX_BATCH_ITEMS as u64) as usize)
    }

    /// Batch buffers of at least these sizes (bytes).
    fn buffers(&mut self, item_bytes: u64, result_bytes: u64, parameter_bytes: u64) -> Result<&BatchBuffers, BakeError> {
        let fits =
            |buffers: &BatchBuffers| buffers.items.size() >= item_bytes && buffers.results.size() >= result_bytes && buffers.params.size() >= parameter_bytes;
        if !self.buffers.as_ref().is_some_and(fits) {
            let (gpu, device) = (self.gpu, &self.gpu.device);
            const MIN_BATCH_BUFFER_BYTES: u64 = 256;
            let size = |bytes: u64| bytes.max(MIN_BATCH_BUFFER_BYTES).next_power_of_two().min(gpu.max_buffer()).max(bytes);
            let buffers = scoped(device, "GPU baking: batch buffers", || {
                let buf = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
                let items = buf("tc_bake_items", size(item_bytes), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
                let results = buf("tc_bake_results", size(result_bytes), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
                let staging = buf("tc_bake_staging", results.size(), wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
                let params = buf("tc_bake_params", size(parameter_bytes), wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
                let block = wgpu::BufferBinding { buffer: &params, offset: 0, size: wgpu::BufferSize::new(size_of::<Params>() as u64) };
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("tc_bake"),
                    layout: &gpu.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(block) },
                        wgpu::BindGroupEntry { binding: 1, resource: self.nodes.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: self.tris.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: items.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: results.as_entire_binding() },
                    ],
                });
                BatchBuffers { items, results, staging, params, bind }
            })
            .map_err(BakeError::Tracer)?;
            self.buffers = Some(buffers);
        }

        self.buffers.as_ref().ok_or_else(|| err("no batch buffers"))
    }

    /// Submit a batch and read its result rows in pass order.
    fn run(
        &mut self,
        pipeline: &wgpu::ComputePipeline,
        items: &[u8],
        item_count: usize,
        passes: &[DispatchPass],
        read: impl FnOnce(&[[u32; 4]]),
    ) -> Result<(), BakeError> {
        let gpu = self.gpu;
        let max_groups = gpu.device.limits().max_compute_workgroups_per_dimension as usize;
        let (mut blocks, mut dispatches) = (Vec::new(), Vec::new());
        for (pass_index, pass) in passes.iter().enumerate() {
            let chunk = pass.items_per_dispatch.clamp(pass.items_per_group, max_groups * pass.items_per_group) / pass.items_per_group * pass.items_per_group;
            for offset in (0..item_count).step_by(chunk) {
                let count = chunk.min(item_count - offset);
                dispatches.push((blocks.len() as u32, count.div_ceil(pass.items_per_group) as u32));
                let block = Params { offset: offset as u32, count: count as u32, out: (pass_index * item_count) as u32, ..pass.params };
                blocks.extend_from_slice(bytemuck::bytes_of(&block));
                blocks.resize(blocks.len().next_multiple_of(gpu.stride), 0);
            }
        }

        let (in_bytes, out_bytes) = (items.len() as u64, (item_count * passes.len()) as u64 * size_of::<[u32; 4]>() as u64);
        if in_bytes.max(out_bytes) > gpu.max_buffer() {
            return Err(err("a batch exceeds this GPU's buffer limit"));
        }

        let buffers = self.buffers(in_bytes, out_bytes, blocks.len() as u64)?;
        let device = &gpu.device;
        scoped(device, "GPU baking: dispatch", || {
            gpu.queue.write_buffer(&buffers.items, 0, items);
            gpu.queue.write_buffer(&buffers.params, 0, &blocks);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_bake") });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_bake"), timestamp_writes: None });
                pass.set_pipeline(pipeline);
                for &(offset, groups) in &dispatches {
                    pass.set_bind_group(0, &buffers.bind, &[offset]);
                    pass.dispatch_workgroups(groups, 1, 1);
                }
            }
            encoder.copy_buffer_to_buffer(&buffers.results, 0, &buffers.staging, 0, out_bytes);
            gpu.queue.submit([encoder.finish()]);
        })
        .map_err(BakeError::Tracer)?;

        let slice = buffers.staging.slice(..out_bytes);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(err)?;
        rx.recv().map_err(err)?.map_err(err)?;
        let data = slice.get_mapped_range().map_err(err)?;
        let out = bytemuck::try_cast_slice::<u8, [u32; 4]>(&data).map(read).map_err(err);
        drop(data);
        buffers.staging.unmap();
        out
    }
}

/// A row of `v` (as bits) and `w`.
fn row(v: Vec3, w: u32) -> [u32; 4] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits(), w]
}

impl RayScene for GpuScene<'_> {
    fn closest(&mut self, mesh: usize, rays: &[Ray], ignore_backface: bool) -> Result<Vec<Option<Hit>>, BakeError> {
        let pass = DispatchPass {
            params: Params { root: self.root(mesh)?, flags: u32::from(ignore_backface) * IGNORE_BACKFACE, ..Params::default() },
            items_per_dispatch: RAYS_PER_DISPATCH,
            items_per_group: WORKGROUP as usize,
        };
        let gpu = self.gpu;
        let batch = self.batch_items(size_of::<Ray>(), 1)?;
        let mut hits = Vec::new();
        hits.try_reserve_exact(rays.len()).map_err(err)?;
        hits.resize(rays.len(), None);
        for (rays, destination) in rays.chunks(batch).zip(hits.chunks_mut(batch)) {
            self.check_cancelled()?;
            self.run(&gpu.transfer, bytemuck::cast_slice(rays), rays.len(), std::slice::from_ref(&pass), |out| {
                destination.par_iter_mut().zip(out).for_each(|(hit, &[t, u, v, tri])| {
                    *hit = (tri != NONE).then(|| Hit { t: f32::from_bits(t), tri, u: f32::from_bits(u), v: f32::from_bits(v) });
                });
            })?;
        }

        Ok(hits)
    }

    fn hemispheres(&mut self, passes: &[Hemisphere], queries: &[Query]) -> Result<Vec<Vec<[f32; 4]>>, BakeError> {
        let mut results = vec![Vec::new(); passes.len()];
        if passes.is_empty() || queries.is_empty() {
            return Ok(results);
        }

        let passes: Vec<DispatchPass> = passes
            .iter()
            .map(|h| {
                // Each sample occupies a power-of-two lane group
                let lanes = h.rays.clamp(1, WORKGROUP).next_power_of_two();
                let flags = [(h.uniform, UNIFORM), (h.ground_height.is_some(), GROUND_PLANE), (h.same_key, SAME_KEY)]
                    .iter()
                    .filter(|(on, _)| *on)
                    .fold(0, |f, (_, b)| f | b);
                let params = Params {
                    kind: u32::from(h.kind == RayKind::Thickness),
                    rays: h.rays,
                    dmax: h.dmax,
                    min_distance: h.min_distance,
                    attenuation: match h.attenuation {
                        AmbientOcclusionAttenuation::None => 0,
                        AmbientOcclusionAttenuation::Linear => 1,
                        AmbientOcclusionAttenuation::Smooth => 2,
                    },
                    ground_height: h.ground_height.unwrap_or(0.0),
                    backface_mode: match h.ignore_backface {
                        BackfaceMode::Never => 0,
                        BackfaceMode::Always => 1,
                        BackfaceMode::ByMeshName => 2,
                    },
                    eps: h.eps,
                    cos_max: h.cos_max,
                    sin_max: h.sin_max,
                    flags,
                    lanes,
                    ..Params::default()
                };
                DispatchPass { params, items_per_dispatch: RAYS_PER_DISPATCH / h.rays.max(1) as usize, items_per_group: (WORKGROUP / lanes) as usize }
            })
            .collect();
        let gpu = self.gpu;
        let batch = self.batch_items(size_of::<[[u32; 4]; 4]>(), passes.len())?;
        for output in &mut results {
            output.try_reserve_exact(queries.len()).map_err(err)?;
        }
        let mut items = vec![[[0u32; 4]; 4]; batch.min(queries.len())];
        for chunk in queries.chunks(batch) {
            self.check_cancelled()?;
            let roots = &self.roots;
            let input = &mut items[..chunk.len()];
            input.par_iter_mut().zip(chunk).try_for_each(|(item, q)| {
                let root = roots.get(q.mesh as usize).copied().ok_or_else(|| err(format!("no scene mesh {}", q.mesh)))?;
                *item = [row(q.pos, q.rot[0].to_bits()), row(q.nrm, q.rot[1].to_bits()), row(q.geo, q.key), [root, 0, 0, 0]];
                Ok::<_, BakeError>(())
            })?;
            self.run(&gpu.hemisphere, bytemuck::cast_slice(input), chunk.len(), &passes, |out| {
                for (output, rows) in results.iter_mut().zip(out.chunks_exact(chunk.len())) {
                    output.extend_from_slice(bytemuck::cast_slice(rows));
                }
            })?;
        }

        Ok(results)
    }
}
