use texturecraft_compose::projector_depth::GridSetup;
use texturecraft_geom::{Mesh, glam::Vec2};

/// What one grid rasterizes: the mesh's corners in the view and the triangles the view sees
#[derive(Debug)]
pub(crate) struct GridJob {
    pub(super) corners: Vec<[f32; 4]>,
    pub(super) triangles: Vec<[u32; 4]>,
    pub(super) origin: Vec2,
    pub(super) cell: Vec2,
    pub(crate) side: u32,
}

impl GridJob {
    pub(crate) fn new(setup: &GridSetup, mesh: &Mesh) -> Self {
        let corners = setup.projected.iter().map(|corner| corner.map_or([0.0; 4], |corner| corner.extend(1.0).to_array())).collect();
        let seen = |index: u32| setup.projected.get(index as usize).is_some_and(Option::is_some);
        let triangles =
            mesh.indices.as_chunks::<3>().0.iter().filter(|indices| indices.iter().all(|&index| seen(index))).map(|&[a, b, c]| [a, b, c, 0]).collect();
        Self { corners, triangles, origin: setup.origin, cell: setup.cell, side: setup.grid_side as u32 }
    }

    /// Peak bytes of the uniform, mesh inputs, two cell buffers and the aligned copy source.
    pub(crate) fn gpu_bytes(&self) -> u64 {
        let side = u64::from(self.side);
        let mesh = (self.corners.len().max(1) + self.triangles.len().max(1)) as u64 * size_of::<[u32; 4]>() as u64;
        let cells = (side * side * 4).max(4);
        let front = (u64::from(self.row_words()) * side * 4).max(4);
        size_of::<[u32; 12]>() as u64 + mesh + cells * 2 + front
    }

    /// Words per output row: three per cell, padded to the copy alignment
    pub(super) fn row_words(&self) -> u32 {
        (self.side * 3).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT / 4)
    }
}
