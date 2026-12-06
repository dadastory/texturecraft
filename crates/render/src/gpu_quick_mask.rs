//! Compose the Quick Mask overlay from the viewport's current material and brush coverage.

use std::collections::BTreeMap;
use texturecraft_texel::{TILE, TileImage};

mod quick_mask_alpha;
mod quick_mask_gpu;
mod quick_mask_overlay;

pub use quick_mask_alpha::QuickMaskAlpha;
pub(crate) use quick_mask_gpu::QuickMaskGpu;
pub use quick_mask_overlay::QuickMaskOverlay;

fn coverage_texture(device: &wgpu::Device, (width, height): (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tc_quick_mask_coverage"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R16Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn upload_coverage(device: &wgpu::Device, queue: &wgpu::Queue, extent: (u32, u32), mask: &TileImage) -> wgpu::TextureView {
    let texture = coverage_texture(device, extent);
    if let Some((origin, size, coverage)) = coverage_pixels(extent, mask) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { origin, ..texture.as_image_copy() },
            bytemuck::cast_slice(&coverage),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 2), rows_per_image: None },
            size,
        );
    }
    texture.create_view(&Default::default())
}

fn coverage_pixels(extent: (u32, u32), mask: &TileImage) -> Option<(wgpu::Origin3d, wgpu::Extent3d, Vec<u16>)> {
    let (columns, rows) = extent;
    let (width, height) = (mask.width(), mask.height());
    let mut tiles = mask.allocated();
    let (first_x, first_y) = tiles.next()?;
    let (min_x, min_y, max_x, max_y) =
        tiles.fold((first_x, first_y, first_x, first_y), |(left, top, right, bottom), (x, y)| (left.min(x), top.min(y), right.max(x), bottom.max(y)));

    // Use wide products because a UDIM atlas can span many full-resolution blocks
    let edge = |tile: u32, source: u32, display: u32| {
        ((u64::from(tile) * u64::from(TILE)).min(u64::from(source)) * u64::from(display)).div_ceil(u64::from(source)) as u32
    };
    let sample = |pixel: u32, source: u32, display: u32| (u64::from(pixel) * u64::from(source) / u64::from(display)) as u32 % TILE;
    let origin = wgpu::Origin3d { x: edge(min_x, width, columns), y: edge(min_y, height, rows), z: 0 };
    let size = wgpu::Extent3d { width: edge(max_x + 1, width, columns) - origin.x, height: edge(max_y + 1, height, rows) - origin.y, depth_or_array_layers: 1 };
    if size.width == 0 || size.height == 0 {
        return None;
    }

    // The new texture is zero outside the painted region
    let mut coverage = vec![0u16; size.width as usize * size.height as usize];
    for (tile_x, tile_y) in mask.allocated() {
        let Some(tile) = mask.tile(tile_x, tile_y) else { continue };
        let left = edge(tile_x, width, columns);
        let right = edge(tile_x + 1, width, columns);
        for y in edge(tile_y, height, rows)..edge(tile_y + 1, height, rows) {
            let offset = (y - origin.y) as usize * size.width as usize + (left - origin.x) as usize;
            let row = sample(y, height, rows) as usize * TILE as usize;
            let destination = &mut coverage[offset..offset + (right - left) as usize];
            if columns == width {
                destination.copy_from_slice(&tile[row..row + destination.len()]);
            } else {
                for (value, x) in destination.iter_mut().zip(left..right) {
                    *value = tile[row + sample(x, width, columns) as usize];
                }
            }
        }
    }
    Some((origin, size, coverage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_udim_masks_the_correct_display_texel() {
        let size = (8192, 819200);
        let extent = crate::aux_extent(size, crate::set_shift(size, 0, 8192));
        let mut mask = TileImage::new(size.0, size.1, 1);
        let display_y = extent.1 - 1;
        let source_y = (u64::from(display_y) * u64::from(size.1) / u64::from(extent.1)) as u32;
        mask.set(0, source_y, &[u16::MAX]);

        let (origin, region, pixels) = coverage_pixels(extent, &mask).unwrap();

        let pixel = (display_y - origin.y) as usize * region.width as usize;
        assert_eq!(origin.x, 0);
        assert_eq!(pixels[pixel], mask.get(0, source_y)[0]);
        assert_eq!(pixels.iter().filter(|&&alpha| alpha != 0).count(), 1);
    }
}
