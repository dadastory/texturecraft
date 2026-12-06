//! Projector depth grids for the GPU compositor's depth culling (P1): the CPU evaluator's grids
//! (`texturecraft_compose::projector_depth`) from the same setup, rasterized on the GPU into
//! exact-f32 planes of the image atlas so the shader culls with the same numbers. The GPU
//! rasterizes every cell, so a mesh of many large triangles keeps the full grid.

use std::sync::{Arc, Mutex, Weak};

use texturecraft_compose::fill_copies::FillCopies;
use texturecraft_compose::pattern::mesh_frame;
use texturecraft_compose::projector_depth::{GRID_SIDE, copy_grid_side};
use texturecraft_compose::projector_view::ProjectorView;
use texturecraft_core::{FillSymmetry, Projection};
use texturecraft_geom::Mesh;
use texturecraft_geom::glam::Vec3;

use crate::gpu_tile_pattern::RawPlane;

/// Words of one copy's entry in a depth directory (`P1_DEPTH_ENTRY_WORDS` in composite_projection.wgsl)
pub(crate) const ENTRY_WORDS: usize = 10;

/// Views whose grids stay cached for the last mesh besides the ones the last program used
const MAX_CACHED_VIEWS: usize = 8;

/// A fill's projector view and, with symmetry on, its copies about the mesh's centre and radius
type ViewKey = (ProjectorView, Option<(FillSymmetry, Vec3, f32)>);

/// One grid per symmetry copy (one without symmetry), None where a copy sees nothing
pub(crate) type FillGrids = Arc<[Option<Arc<DepthGrid>>]>;

/// Grids by view, the last program's first
type CachedViews = Vec<(ViewKey, Option<FillGrids>)>;

/// The last mesh's grids, so a recompiled program keeps its atlas planes
static CACHE: Mutex<(Weak<Mesh>, CachedViews)> = Mutex::new((Weak::new(), Vec::new()));

#[path = "gpu_depth_grid/gpu_projector_depth.rs"]
mod gpu_projector_depth;
#[path = "gpu_depth_grid/depth_grid.rs"]
mod grid;
#[path = "gpu_depth_grid/grid_job.rs"]
mod grid_job;

pub(crate) use gpu_projector_depth::GpuProjectorDepth;
pub(crate) use grid::DepthGrid;
pub(crate) use grid_job::GridJob;

/// The directory entry of a copy without a grid: it culls nothing.
pub(crate) fn missing_entry() -> [u32; ENTRY_WORDS] {
    let mut entry = [0; ENTRY_WORDS];
    entry[0] = u32::MAX;
    entry
}

/// The depth grids of each depth-culled projection over `mesh` with its symmetry, one per copy,
/// as the CPU evaluator builds them (compose `EvaluationInputs::projector_depth`); None where a
/// projection culls nothing. The cache keeps every view this program asks for, then the most
/// recent others, so a recompile of a program with many culled fills rebuilds nothing.
pub(crate) fn depth_grids(mesh: &Arc<Mesh>, bounds: (Vec3, Vec3), requests: &[(Projection, Option<FillSymmetry>)]) -> Vec<Option<FillGrids>> {
    if requests.is_empty() {
        return Vec::new();
    }

    let (center, radius) = mesh_frame(bounds);
    let keys: Vec<Option<ViewKey>> = requests
        .iter()
        .map(|(projection, symmetry)| {
            let view = ProjectorView::of(projection, bounds)?;

            // Flipping the image leaves the projector's depth view unchanged
            let copies = symmetry.map(|symmetry| (FillSymmetry { flip: [false; 2], ..symmetry }, center, radius));
            Some((view, copies))
        })
        .collect();

    let mut cache = CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.0.upgrade().is_none_or(|cached| !Arc::ptr_eq(&cached, mesh)) {
        *cache = (Arc::downgrade(mesh), Vec::new());
    }

    let mut used: CachedViews = Vec::new();
    let grids = keys
        .iter()
        .map(|key| {
            let key = (*key)?;
            if let Some((_, grids)) = used.iter().find(|(cached, _)| *cached == key) {
                return grids.clone();
            }

            let grids = match cache.1.iter().position(|(cached, _)| *cached == key) {
                Some(index) => cache.1.remove(index).1,
                None => build(mesh, key),
            };
            used.push((key, grids.clone()));
            grids
        })
        .collect();

    // This program's views stay, then the most recent others
    let older = std::mem::take(&mut cache.1);
    used.extend(older.into_iter().take(MAX_CACHED_VIEWS));
    cache.1 = used;
    grids
}

fn build(mesh: &Arc<Mesh>, (view, copies): ViewKey) -> Option<FillGrids> {
    let Some((symmetry, center, radius)) = copies else {
        return DepthGrid::new(view, mesh, None, GRID_SIDE).map(|grid| Arc::from([Some(grid)]));
    };

    let copies = FillCopies::new(&symmetry, center, center, radius);
    let count = symmetry.copies();
    let side = copy_grid_side(count as usize);
    let grids: FillGrids = (0..count).map(|index| DepthGrid::new(view, mesh, Some(copies.copy(index)), side)).collect();

    grids.iter().any(Option::is_some).then_some(grids)
}
