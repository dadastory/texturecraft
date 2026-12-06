//! Image fill bindings, world-space decal frames and projector depth grids for the GPU compositor.

use std::sync::Arc;

use texturecraft_compose::{
    ImageRes, ImageStore,
    pattern::{decal_axes, mesh_frame},
};
use texturecraft_core::{Decal, DecalFlip, FillSymmetry, Projection, Sampling};
use texturecraft_geom::{Mesh, glam::Vec3};

use crate::gpu_tile_pattern::{AtlasMips, RawPlane, TileImageAtlas};

#[path = "gpu_depth_grid.rs"]
mod depth_grid;
pub(crate) use depth_grid::{DepthGrid, GpuProjectorDepth};
use depth_grid::{FillGrids, depth_grids, missing_entry};

pub(crate) const IMAGE_SOURCE_OPCODE: u32 = 14;
pub(crate) const DECAL_PROJECTION: u32 = 9;

mod decal_source;
mod image_use;
mod material_images;

pub(crate) use decal_source::DecalAlpha;
use decal_source::DecalSource;
pub(crate) use image_use::ImageUse;
pub(crate) use material_images::MaterialImages;

/// The word of a decal's alpha image (`composite_projection.wgsl` reads it for P1's frames)
const DECAL_ALPHA_WORD: usize = 11;

/// An alpha word with this bit names a list of alpha candidates (its count, then each image
/// record, or this bit and a tile-image table's offset) instead of one image record
/// (`DECAL_ALPHA_LIST` and `decal_alpha_image` in composite.wgsl)
const DECAL_ALPHA_LIST: u32 = 0x8000_0000;

/// The words of a decal that projects nothing (the built-in decal path skips it), keeping its
/// alpha image for P1's frames
fn unplaced_decal_words(alpha: u32) -> [u32; 16] {
    let mut words = [0; 16];
    words[DECAL_ALPHA_WORD] = alpha;
    words
}

fn decal_words(decal: &Decal, alpha: u32, center: Vec3, radius: f32) -> [u32; 16] {
    let Some((origin, right, up, normal)) = decal_axes(decal) else {
        return unplaced_decal_words(alpha);
    };

    // The UV surface buffer already stores positions relative to this center and radius
    let origin = (origin - center) / radius;
    let right = right * (radius / decal.size[0].max(1e-6));
    let up = up * (radius / decal.size[1].max(1e-6));
    let depth = decal.depth.max(1e-6) / radius;
    let flags = 1 | (u32::from(decal.flip[0]) << 1) | (u32::from(decal.flip[1]) << 2);
    let (flags, mirror) = decal.symmetry.map_or((flags, 0.0), |symmetry| {
        let flip = match symmetry.flip {
            DecalFlip::None => 0,
            DecalFlip::U => 1 << 5,
            DecalFlip::V => 1 << 6,
        };
        (flags | ((u32::from(symmetry.axis.min(2)) + 1) << 3) | flip, symmetry.offset / radius)
    });
    [
        origin.x.to_bits(),
        origin.y.to_bits(),
        origin.z.to_bits(),
        flags,
        right.x.to_bits(),
        right.y.to_bits(),
        right.z.to_bits(),
        mirror.to_bits(),
        up.x.to_bits(),
        up.y.to_bits(),
        up.z.to_bits(),
        alpha,
        normal.x.to_bits(),
        normal.y.to_bits(),
        normal.z.to_bits(),
        depth.to_bits(),
    ]
}
