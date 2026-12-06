//! A bounded, disposable material image for a viewport with a cold composite.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use texturecraft_compose::{BakedMaps, Composite, DisplayKind, ImageStore, Inputs, PixelStore, all_tiles, composite_tiles, kinds_for, tile_bytes};
use texturecraft_core::{AoMixing, Channel, Project};
use texturecraft_geom::{Mesh, UvGBuffer};
use texturecraft_texel::TILE;

use crate::Session;
use crate::composite_device::{CompositeDevice, CompositeJob};
use crate::gpu_failure::GpuFailure;

/// Packed display maps, sampled across the entire atlas before full-size tiles arrive.
pub struct MaterialOverview {
    pub size: (u32, u32),
    pub maps: Vec<(DisplayKind, Vec<u8>)>,
}

mod histogram;
pub use histogram::{HistogramInput, HistogramRequest, PanelHistogram};
mod overview_snapshot;
pub use overview_snapshot::OverviewSnapshot;

impl Session {
    /// Evaluate the ordinary material stack on a small UV grid, sharing its source pixels,
    /// images and bakes. This never enters a paint, undo or export cache.
    pub fn material_overview(&self, ts: usize, max_edge: u32) -> Option<MaterialOverview> {
        self.overview_snapshot(ts, max_edge)?.on_cpu()
    }

    /// What [`Self::material_overview`] reads, owned: render it on another thread
    pub fn overview_snapshot(&self, ts: usize, max_edge: u32) -> Option<OverviewSnapshot> {
        let project = self.solo_view().unwrap_or_else(|| self.doc.project.clone());
        self.overview_snapshot_with_project(ts, max_edge, project)
    }

    fn overview_snapshot_with_project(&self, ts: usize, max_edge: u32, project: Project) -> Option<OverviewSnapshot> {
        let set = project.texture_sets.get(ts)?;
        let (w, h) = set.size();
        const MAX_OVERVIEW_EDGE: u32 = 256;
        let limit = max_edge.clamp(TILE, MAX_OVERVIEW_EDGE);
        let mut shift = 0;
        while w.max(h) >> shift > limit {
            shift += 1;
        }
        let cache = self.caches.get(ts)?;
        Some(OverviewSnapshot {
            ts,
            shift,
            project,
            pixels: self.doc.pixels.clone(),
            baked: self.doc.baked.get(&ts).cloned().unwrap_or_default(),
            images: self.images.clone(),
            mesh: self.mesh.clone(),
            gbuf: cache.gbuf.clone(),
            padding: cache.dilation.mixed_coverage(),
        })
    }
}

fn pack_overview(composite: &Composite, baked: &BakedMaps, ao_mixing: AoMixing, channels: &[Channel], tiles: &[(u32, u32)]) -> Vec<(DisplayKind, Vec<u8>)> {
    let (width, height) = (composite.resolution, composite.height);
    kinds_for(channels)
        .map(|kind| {
            let stride = kind.bytes_per_texel();
            let mut image = vec![0; width as usize * height as usize * stride];
            for &(tx, ty) in tiles {
                let data = tile_bytes(composite, baked, ao_mixing, kind, tx, ty);
                let (left, top) = (tx * TILE, ty * TILE);
                let row_bytes = (width - left).min(TILE) as usize * stride;
                for (row, src) in data.chunks_exact(TILE as usize * stride).take((height - top) as usize).enumerate() {
                    let offset = ((top as usize + row) * width as usize + left as usize) * stride;
                    image[offset..offset + row_bytes].copy_from_slice(&src[..row_bytes]);

                    // A preview tile can span several mixed-resolution UDIM blocks
                    if kind == DisplayKind::Extra {
                        for (x, px) in image[offset..offset + row_bytes].chunks_exact_mut(stride).enumerate() {
                            px[3] = (-32.0 * composite.block_scales.at(left + x as u32, top + row as u32).log2()).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            (kind, image)
        })
        .collect()
}
