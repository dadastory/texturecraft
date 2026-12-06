use super::{ROWS, UvGBuffer, Weak, write_input};
use rayon::prelude::*;

pub(super) struct SurfaceCache {
    pub(super) gbuf: Weak<UvGBuffer>,
    pub(super) view: wgpu::TextureView,
    pub(super) vertices: Option<wgpu::Buffer>,
    pub(super) next_row: u32,
    pub(super) brush_pending: bool,
}

impl SurfaceCache {
    /// Upload only these rows. The last band may be shorter than the working buffer.
    pub(super) fn write_through(&mut self, queue: &wgpu::Queue, grid: &UvGBuffer, end: u32) {
        let mut pixels = Vec::new();
        while self.next_row < end {
            let rows = ROWS.min(end - self.next_row);
            let indices = (self.next_row as usize * grid.width as usize)..((self.next_row + rows) as usize * grid.width as usize);
            let size = (grid.width, rows);
            let origin = (self.next_row, 0);
            if self.vertices.is_some() {
                grid.tri[indices.clone()]
                    .par_iter()
                    .zip(&grid.bary[indices])
                    .map(|(&tri, &[u, v])| {
                        let pack = |v| u32::from(texturecraft_texel::to_u16(v));
                        [tri, pack(u) | (pack(v) << 16)]
                    })
                    .collect_into_vec(&mut pixels);
                write_input(queue, self.view.texture(), size, origin, &pixels);
            } else {
                write_input(queue, self.view.texture(), size, origin, &grid.tri[indices]);
            }
            self.next_row += rows;
        }
    }
}
