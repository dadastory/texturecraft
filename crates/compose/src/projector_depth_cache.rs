use std::sync::{Arc, Mutex, PoisonError, Weak};

use texturecraft_geom::Mesh;

use crate::cache_budget::{CacheLedger, Evict};
use crate::fill_depth::{FillDepth, FillDepthKey};
use crate::micro_detail::AnchorHeightCache;

pub(crate) type ViewDepth = (FillDepthKey, Option<Arc<FillDepth>>);

mod projector_depth_entry;

use projector_depth_entry::ProjectorDepthEntry;

/// Reuse projector depth maps for one mesh across tile batches; the cache ledger evicts them.
#[derive(Default)]
pub struct ProjectorDepthCache {
    mesh: Weak<Mesh>,
    maps: Arc<Mutex<Vec<ProjectorDepthEntry>>>,
    /// Held while a view builds, so tile workers wait for a single build
    building: Mutex<()>,
    pub(crate) micro_heights: AnchorHeightCache,
    /// The ledger the views count in, or the app's when unset
    ledger: Option<Arc<CacheLedger>>,
}

impl ProjectorDepthCache {
    pub(crate) fn bind(&mut self, mesh: &Arc<Mesh>) {
        if !std::ptr::eq(self.mesh.as_ptr(), mesh.as_ref()) {
            let maps = std::mem::take(&mut *self.maps.lock().unwrap_or_else(PoisonError::into_inner));
            drop(maps);
            self.micro_heights = AnchorHeightCache::default();
            self.mesh = Arc::downgrade(mesh);
        }
    }

    /// Whether its depth maps were built for `mesh`
    pub(crate) fn serves(&self, mesh: &Mesh) -> bool {
        std::ptr::eq(self.mesh.as_ptr(), mesh)
    }

    pub(crate) fn get(&self, mesh: &Mesh, key: FillDepthKey) -> Option<Arc<FillDepth>> {
        let cached = |maps: &Mutex<Vec<ProjectorDepthEntry>>| {
            let maps = maps.lock().unwrap_or_else(PoisonError::into_inner);
            maps.iter().find(|entry| entry.view.0 == key).map(|entry| {
                entry.ticket.touch();
                entry.view.1.clone()
            })
        };
        if let Some(depth) = cached(&self.maps) {
            return depth;
        }

        // Rasterization is serial so tile workers can wait for a single build
        let _building = self.building.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(depth) = cached(&self.maps) {
            return depth;
        }

        let depth = FillDepth::build(mesh, key).map(Arc::new);
        let bytes = depth.as_ref().map_or(0, |map| map.bytes());
        let owner: Weak<dyn Evict> = Arc::downgrade(&self.maps) as Weak<dyn Evict>;
        let ledger = self.ledger.as_ref().unwrap_or_else(|| crate::cache_budget::ledger());
        {
            let mut maps = self.maps.lock().unwrap_or_else(PoisonError::into_inner);
            maps.push(ProjectorDepthEntry { view: (key, depth.clone()), ticket: ledger.register(owner, bytes) });
        }
        ledger.trim();

        depth
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projector_view::ProjectorView;
    use texturecraft_core::{Projection, Projector, UvTransform};
    use texturecraft_geom::primitives;

    #[test]
    fn eviction_and_mesh_replacement_release_maps_after_the_last_reader() {
        let mut cache = ProjectorDepthCache::default();
        let mut mesh = Arc::new(primitives::plane(2.0, 2));
        let mesh_reference = Arc::downgrade(&mesh);
        let bounds = mesh.bounds();
        let mut maps = Vec::new();
        let mut first_reader = None;

        const VIEWS_IN_BUDGET: usize = 8;
        cache.bind(&mesh);

        // Every view of the plane holds the same bytes; the system tells nothing, so only the cap evicts
        let projection =
            Projection::Planar { scale: 1.0, axis: 1, offset: [0.0; 3], uv: UvTransform::default(), projector: Projector::depth_culled(), placed: None };
        let view_bytes = FillDepth::build(&mesh, (ProjectorView::of(&projection, bounds).unwrap(), None)).unwrap().bytes();
        let ledger = CacheLedger::new(Box::new(|| crate::cache_budget::Memory { total: 0, available: 0 }));
        ledger.set_cap_bytes(Some(VIEWS_IN_BUDGET * view_bytes));
        cache.ledger = Some(ledger);
        for angle_degrees in 0..VIEWS_IN_BUDGET + 4 {
            let mut projector = Projector::depth_culled();
            projector.rotation[2] = angle_degrees as f32;
            let projection = Projection::Planar { scale: 1.0, axis: 1, offset: [0.0; 3], uv: UvTransform::default(), projector, placed: None };
            let view = ProjectorView::of(&projection, bounds).unwrap();
            let map = cache.get(&mesh, (view, None)).unwrap();
            let reused = cache.get(&mesh, (view, None)).unwrap();

            assert!(Arc::ptr_eq(&map, &reused));
            maps.push(Arc::downgrade(&map));
            if angle_degrees == 0 {
                first_reader = Some(map);
            }
        }

        assert_eq!(maps.iter().filter(|map| map.upgrade().is_some()).count(), VIEWS_IN_BUDGET + 1);
        drop(first_reader);

        assert_eq!(maps.iter().filter(|map| map.upgrade().is_some()).count(), VIEWS_IN_BUDGET);

        // Mutating a uniquely held Arc disassociates its weak references
        Arc::make_mut(&mut mesh).positions[0].y += 1.0;

        assert!(mesh_reference.upgrade().is_none());
        cache.bind(&mesh);

        assert!(maps.iter().all(|map| map.upgrade().is_none()));

        let projection =
            Projection::Planar { scale: 1.0, axis: 1, offset: [0.0; 3], uv: UvTransform::default(), projector: Projector::depth_culled(), placed: None };
        let view = ProjectorView::of(&projection, mesh.bounds()).unwrap();
        let last_map = Arc::downgrade(&cache.get(&mesh, (view, None)).unwrap());

        drop(cache);

        assert!(last_map.upgrade().is_none());
    }
}
