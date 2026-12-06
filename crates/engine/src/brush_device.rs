//! A desktop renderer can supply stroke alpha without making the engine depend on wgpu.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

use texturecraft_compose::{ImageRes, PaintTarget, Stencil};
use texturecraft_core::Channel;
use texturecraft_geom::{Bvh, Mesh, UvGBuffer};
use texturecraft_paint::{BrushSettings, EyeDepth, Stamp, UvStamp};
use texturecraft_texel::TileImage;

pub type BrushTiles = BTreeSet<(u32, u32)>;
/// Stencil samples by document tile, in row-major linear RGBA.
pub type ProjectedTiles = BTreeMap<(u32, u32), Vec<[f32; 4]>>;

mod brush_backend;
mod brush_surface;
mod device_stroke_preview;

pub use brush_backend::BrushBackend;
pub use brush_surface::BrushSurface;
pub use device_stroke_preview::DeviceStrokePreview;

pub trait BrushDevice: Send + Sync {
    /// A stroke on the device. A refusal paints the stroke on the CPU; a device error fails it.
    fn start(&self, surface: BrushSurface) -> std::result::Result<Box<dyn DeviceStroke>, crate::gpu_failure::GpuFailure>;

    /// A stroke confined to the UV view can skip preparing world geometry and visibility.
    fn start_for_view(&self, surface: BrushSurface, _uv_only: bool) -> std::result::Result<Box<dyn DeviceStroke>, crate::gpu_failure::GpuFailure> {
        self.start(surface)
    }
}

/// Nonempty and empty tile coordinates copied in this batch, with the cumulative sparse coverage.
pub type AlphaBatch<'a> = dyn FnMut(&TileImage, &[(u32, u32)]) + 'a;
/// An immutable stroke reader that owns the GPU resources through the last batch.
pub type AlphaReader = Box<dyn FnOnce(&BrushTiles, &mut AlphaBatch<'_>) -> std::result::Result<TileImage, String> + Send>;

pub trait DeviceStroke: Send + Sync {
    /// World dabs; without `use_view` they skip the camera's visibility test and backface
    /// culling (a 3D path's surface samples, as the CPU paints them)
    fn append_world(&mut self, stamps: &[Stamp], use_view: bool) -> std::result::Result<BrushTiles, String>;

    fn append_uv(&mut self, stamps: &[UvStamp]) -> std::result::Result<BrushTiles, String>;

    fn read_alpha(&self, tiles: &BrushTiles) -> std::result::Result<TileImage, String>;

    fn release_reader(&self) -> Option<AlphaReader> {
        None
    }

    fn read_projection(&self, tiles: &BrushTiles) -> std::result::Result<ProjectedTiles, String>;

    /// A clone's or smudge's stroke alpha and carried values (straight, encoded) of `tiles`
    fn read_carried(&self, _tiles: &BrushTiles) -> std::result::Result<(TileImage, BTreeMap<Channel, TileImage>), String> {
        Err("This brush device carries no values.".into())
    }

    /// Each carried channel's own stroke alpha of `tiles`, for a source with per-channel coverage
    fn read_channel_alphas(&self, _tiles: &BrushTiles) -> std::result::Result<BTreeMap<Channel, TileImage>, String> {
        Err("This brush device carries no per-channel alphas.".into())
    }

    /// A smudge's trails so far, for a CPU stroke that continues it
    fn read_smudge_lanes(&self, _tiles: &BrushTiles) -> std::result::Result<Vec<texturecraft_paint::SmudgeLane>, String> {
        Err("This brush device carries no values.".into())
    }

    fn as_any(&self) -> &dyn Any;
}
