use texturecraft_geom::{Mesh, glam::Vec3};

use crate::gpu_memory::StagingBudget;

/// The bake shader reads only position and normal
type BakeVertex = [[f32; 3]; 2];

/// The high poly bake mode draws over the low poly
pub(crate) struct HighPolyGpu {
    device: wgpu::Device,
    /// Which mesh the buffers hold
    pub(crate) id: u64,
    pub(crate) vertices: wgpu::Buffer,
    pub(crate) vertex_count: usize,
    pub(crate) indices: wgpu::Buffer,
    pub(crate) index_count: u32,
    /// One value per vertex: 1 where the bake's rays miss it (drawn red), 0 where they reach it
    pub(crate) missed: wgpu::Buffer,
}

impl HighPolyGpu {
    pub(crate) const VERTEX_STRIDE: u64 = size_of::<BakeVertex>() as u64;

    pub(crate) fn upload(device: &wgpu::Device, queue: &wgpu::Queue, mesh: &Mesh, id: u64) -> Result<Self, String> {
        let vertex_count = mesh.positions.len();
        let vertex_bytes = (vertex_count as u64).saturating_mul(Self::VERTEX_STRIDE);
        let index_bytes = size_of_val(mesh.indices.as_slice()) as u64;
        let limit = device.limits().max_buffer_size;
        if mesh.indices.len() > u32::MAX as usize || vertex_bytes.max(index_bytes) > limit {
            return Err(format!("High-poly visualization exceeds the GPU buffer limit ({limit} bytes). Use a smaller preview mesh or hide the high poly."));
        }

        StagingBudget::for_frame().upload_mesh(device, queue, "high-poly visualization", |staging| {
            let vertices = StagingBudget::mesh_buffer(device, "tc_bake_high_vb", vertex_bytes, wgpu::BufferUsages::VERTEX);
            let per_piece = StagingBudget::BYTES / size_of::<BakeVertex>();
            let mut packed = Vec::with_capacity(vertex_count.min(per_piece));
            for (piece, positions) in mesh.positions.chunks(per_piece).enumerate() {
                let start = piece * per_piece;
                packed.clear();
                packed.extend(positions.iter().enumerate().map(|(i, p)| [p.to_array(), mesh.normals.get(start + i).copied().unwrap_or(Vec3::Y).to_array()]));
                staging.write_buffer(device, queue, &vertices, start as u64 * Self::VERTEX_STRIDE, bytemuck::cast_slice(&packed))?;
            }
            drop(packed);

            let indices = staging.upload_buffer(device, queue, "tc_bake_high_ib", bytemuck::cast_slice(&mesh.indices), wgpu::BufferUsages::INDEX)?;

            // New buffers read as zero until the matching-error worker supplies colors
            let missed = StagingBudget::mesh_buffer(device, "tc_bake_high_missed", vertex_count as u64 * size_of::<f32>() as u64, wgpu::BufferUsages::VERTEX);
            Ok(Self { device: device.clone(), id, vertices, vertex_count, indices, index_count: mesh.indices.len() as u32, missed })
        })
    }

    pub(crate) fn update_missed(&self, queue: &wgpu::Queue, missed: &[f32]) -> Result<(), String> {
        StagingBudget::for_frame().upload_mesh(&self.device, queue, "high-poly matching errors", |staging| {
            staging.write_buffer(&self.device, queue, &self.missed, 0, bytemuck::cast_slice(missed))
        })
    }
}
