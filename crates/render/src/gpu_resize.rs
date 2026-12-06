//! Bilinear GPU resampling of the document's sparse, premultiplied paint tiles.

use std::sync::Arc;

use texturecraft_texel::{TILE, TILE_AREA, TileImage};

use crate::paint_window::TileWindow;

const OUTPUT_BYTES: u64 = 8 << 20;
const INPUT_BYTES: u64 = 32 << 20;
/// Keeps both center mapping and Q16 weight rounding within a WGSL u32.
const MAX_INTEGER_RESIZE_SIDE: u32 = 32_768;

mod paint_resampler;

pub use paint_resampler::PaintResampler;

fn source_footprint(src: &TileImage, size: [u32; 2], dest: TileWindow) -> ([u32; 2], [u32; 2]) {
    src.resize_footprint(size, std::array::from_fn(|axis| dest.origin[axis]..dest.origin[axis] + dest.size[axis]))
}

fn buffer(device: &wgpu::Device, slot: &mut Option<wgpu::Buffer>, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    if let Some(buffer) = slot.as_ref().filter(|buffer| buffer.size() >= size) {
        return buffer.clone();
    }

    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
    *slot = Some(buffer.clone());
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_resize_preserves_sparse_color_and_signed_channel_tiles() {
        let Ok(gpu) = crate::headless::Headless::new() else { return };
        eprintln!("Paint resize adapter: {:?}", gpu.device.adapter_info());
        let mut accelerator = PaintResampler::new(&gpu.device, &gpu.queue).unwrap();
        for (components, empty) in [(4, &[0, 0, 0, 0][..]), (2, &[32768, 0][..])] {
            let mut image = TileImage::new(192, 128, components);
            image.set(63, 63, &[4096, 61440, 1000, 65535]);
            image.set(64, 64, &[60000, 30000, 5000, 65535]);
            image.set(191, 127, &[65535, 1, 65534, 32768]);
            for size in [(384, 256), (96, 64), (87, 135), (1, 1), (257, 1), (MAX_INTEGER_RESIZE_SIDE, 1)] {
                let actual = accelerator.resize(&image, size, empty, || false).unwrap();
                let expected = image.resampled(size.0, size.1, empty);
                assert_eq!(actual.allocated().collect::<Vec<_>>(), expected.allocated().collect::<Vec<_>>());
                for (x, y) in expected.allocated() {
                    let gpu = actual.tile(x, y).unwrap();
                    let cpu = expected.tile(x, y).unwrap();
                    assert_eq!(gpu, cpu, "components {components}, size {size:?}, tile {x}/{y}");
                }
            }
        }
    }
}
