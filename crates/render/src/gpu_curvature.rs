//! Derived curvature detail, computed from the bake on the GPU as compose's `curvature_sizes.rs`
//! builds it: each UV tile's block of the bake on its own (a classic set is one block), padded
//! within the block, blurred at a radius of the block's width and coarsened in steps that divide
//! the block. A UV tile smaller than its block covers the bake through its block scale.

use bytemuck::{Pod, Zeroable};
use texturecraft_compose::curvature_sizes::LEVEL_RADII;

use crate::gpu_trace::{entry, storage};

/// The blurred levels: the curvature detail sizes, then the wider ones the wear generators' edges smoothness reaches
pub(crate) const SIZES: usize = LEVEL_RADII.len();
const LINE_WORKGROUP: u32 = 64;
const TILE_WORKGROUP: u32 = 8;
const BOX_PASSES: usize = 3;

mod curvature_gpu;
mod curvature_input;
mod curvature_levels;
mod layout;
mod level;
mod params;

pub(crate) use curvature_gpu::CurvatureGpu;
pub(crate) use curvature_input::CurvatureInput;
pub(crate) use curvature_levels::CurvatureLevels;
use layout::Layout;
use level::Level;
use params::Params;

/// The levels' places in one atlas: each size's radius (texels at 2K, scaled to the block's
/// width) and coarsening step (dividing the block, so no cell spans two UV tiles).
fn plan_atlas(size: [u32; 2], block: [u32; 2], needed: [bool; SIZES], limit: u32) -> Option<([u32; 2], Layout, Vec<Level>)> {
    let radii: Vec<_> =
        LEVEL_RADII.iter().zip(needed).map(|(&radius, needed)| needed.then_some((radius * block[0] as f32 / 2048.0).round().max(1.0) as u32)).collect();
    let initial_width = radii.iter().flatten().map(|&radius| size[0].div_ceil(level_step(block, radius))).max()?;
    if initial_width > limit {
        return None;
    }

    std::iter::successors(Some(initial_width), |&width| (width < limit).then_some(width.saturating_mul(2).min(limit)))
        .filter_map(|width| pack_levels((size, block), &radii, width, limit))
        .min_by_key(|(extent, ..)| u64::from(extent[0]) * u64::from(extent[1]))
}

fn pack_levels((size, block): ([u32; 2], [u32; 2]), radii: &[Option<u32>], row_width: u32, limit: u32) -> Option<([u32; 2], Layout, Vec<Level>)> {
    let mut layout = Layout { levels: [[0; 4]; SIZES], bake_size: [size[0], size[1], block[0], block[1]] };
    let mut levels = Vec::<Level>::new();
    let mut extent = [1, 1];
    let (mut x, mut y, mut row_height) = (0, 0, 0);
    for (&radius, slot) in radii.iter().zip(&mut layout.levels) {
        let Some(radius) = radius else { continue };
        if let Some(previous) = levels.iter().find(|level| level.radius == radius) {
            *slot = [previous.rect[0], previous.rect[1], previous.step, 0];
            continue;
        }

        let step = level_step(block, radius);
        let [width, height] = size.map(|edge| edge.div_ceil(step));
        if x + width > row_width {
            x = 0;
            y += row_height;
            row_height = 0;
        }
        if y + height > limit {
            return None;
        }

        *slot = [x, y, step, 0];
        levels.push(Level { radius, step, rect: [x, y, width, height] });
        x += width;
        row_height = row_height.max(height);
        extent = [extent[0].max(x), extent[1].max(y + row_height)];
    }
    Some((extent, layout, levels))
}

fn level_step(block: [u32; 2], radius: u32) -> u32 {
    let mut step = (radius / 2).max(1).next_power_of_two();
    while block.iter().any(|edge| !edge.is_multiple_of(step)) {
        step /= 2;
    }
    step
}

// Normalize the border support lost to zero padding without a second blurred image
fn inside_weights(length: u32, radius: u32) -> impl Iterator<Item = f32> {
    let length = length as usize;
    let radius = radius as usize;
    let divisor = (radius * 2 + 1) as f64;
    let mut weights = vec![1.0f64; length];
    let mut prefix = vec![0.0f64; length + 1];
    for _ in 0..BOX_PASSES {
        for (index, weight) in weights.iter().enumerate() {
            prefix[index + 1] = prefix[index] + *weight;
        }
        for (index, weight) in weights.iter_mut().enumerate() {
            *weight = (prefix[(index + radius + 1).min(length)] - prefix[index.saturating_sub(radius)]) / divisor;
        }
    }
    weights.into_iter().map(|weight| weight as f32)
}

fn texture(device: &wgpu::Device, label: &str, [width, height]: [u32; 2]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
