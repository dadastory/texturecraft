use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use texturecraft_geom::{Bvh, Mesh, OrbitCamera, glam::Vec2};
use texturecraft_paint::EyeDepth;

/// The view inputs used to classify occlusion when a world-space brush stroke began.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct StrokeView {
    pub(crate) camera: OrbitCamera,
    pub(crate) size: (u32, u32),
    hidden_materials: BTreeSet<usize>,
}

/// Material lookup in mesh order, with the same first range taking priority as `Mesh::material_of`.
fn visible_triangle_mask(mesh: &Mesh, hidden_materials: &BTreeSet<usize>) -> Vec<bool> {
    let mut shown = vec![!hidden_materials.contains(&0); mesh.triangle_count()];
    for submesh in mesh.submeshes.iter().rev() {
        let start = submesh.start.div_ceil(3) as usize;
        let end = (submesh.start.saturating_add(submesh.count).div_ceil(3) as usize).min(shown.len());
        if let Some(range) = shown.get_mut(start..end) {
            range.fill(!hidden_materials.contains(&submesh.material));
        }
    }
    shown
}

pub(crate) fn visible_bvh(mesh: &Mesh, full_bvh: &Arc<Bvh>, hidden_materials: &BTreeSet<usize>) -> Arc<Bvh> {
    if hidden_materials.is_empty() {
        return full_bvh.clone();
    }

    let shown = visible_triangle_mask(mesh, hidden_materials);
    Arc::new(Bvh::new_filtered(mesh, |triangle| shown.get(triangle).copied().unwrap_or(false)))
}

impl StrokeView {
    pub(crate) fn capture(camera: OrbitCamera, viewport: Vec2, sets: &[texturecraft_core::TextureSet]) -> Self {
        Self::with_hidden_materials(camera, viewport, Self::hidden_materials(sets))
    }

    pub(crate) fn with_hidden_materials(camera: OrbitCamera, viewport: Vec2, hidden_materials: BTreeSet<usize>) -> Self {
        let size = ((viewport.x / 2.0).max(64.0) as u32, (viewport.y / 2.0).max(64.0) as u32);
        Self { camera, size, hidden_materials }
    }

    pub(crate) fn hidden_materials(sets: &[texturecraft_core::TextureSet]) -> BTreeSet<usize> {
        let mut hidden_materials = BTreeSet::new();

        // The viewport uses the last texture set mapped to each mesh material
        for set in sets {
            if set.visible {
                hidden_materials.remove(&set.material);
            } else {
                hidden_materials.insert(set.material);
            }
        }

        hidden_materials
    }

    /// Identical triangle selection for cursor rays, exact occlusion and camera depth, the depth
    /// rasterized by `device` when there is one.
    pub(crate) fn visibility(
        &self,
        mesh: &Mesh,
        full_bvh: &Arc<Bvh>,
        previous: Option<(&Self, &Arc<Bvh>)>,
        device: Option<&dyn crate::depth_device::DepthDevice>,
    ) -> Result<(Arc<Bvh>, EyeDepth), String> {
        if self.hidden_materials.is_empty() {
            Ok((full_bvh.clone(), crate::depth_device::eye_depth(device, mesh, &self.camera, self.size, false, &|_| true)?))
        } else {
            let shown = visible_triangle_mask(mesh, &self.hidden_materials);
            let include = |triangle: usize| shown.get(triangle).copied().unwrap_or(false);
            let existing = previous.filter(|(view, _)| self.hidden_materials == view.hidden_materials);
            let bvh = existing.map_or_else(|| Arc::new(Bvh::new_filtered(mesh, include)), |(_, bvh)| bvh.clone());
            Ok((bvh, crate::depth_device::eye_depth(device, mesh, &self.camera, self.size, false, &include)?))
        }
    }
}
