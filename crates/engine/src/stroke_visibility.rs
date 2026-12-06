use std::sync::Arc;

use texturecraft_geom::{Bvh, glam::Vec2};
use texturecraft_paint::EyeDepth;

use crate::{Session, stroke_view::StrokeView};

pub(crate) struct StrokeVisibility {
    mesh_id: u64,
    pub(crate) view: StrokeView,
    bvh: Arc<Bvh>,
    depth: Arc<EyeDepth>,
    /// The depth device that rasterized `depth` (None: the CPU)
    device: Option<Arc<dyn crate::depth_device::DepthDevice>>,
}

/// Whether two depth backends are the same (both the CPU, or one device)
fn same_device(a: Option<&Arc<dyn crate::depth_device::DepthDevice>>, b: Option<&Arc<dyn crate::depth_device::DepthDevice>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b)),
        (None, None) => true,
        _ => false,
    }
}

impl Session {
    /// The stroke view's BVH and camera depth; the depth device's error when it reports one.
    pub(crate) fn stroke_visibility(&mut self, viewport: Vec2) -> Result<(Arc<Bvh>, Arc<EyeDepth>), String> {
        let view = if self.painting_paths {
            StrokeView::with_hidden_materials(self.camera, viewport, self.path_hidden_materials.clone())
        } else {
            StrokeView::capture(self.camera, viewport, &self.doc.project.texture_sets)
        };
        let cached = self.stroke_visibility.as_ref().filter(|scene| scene.mesh_id == self.mesh_id);
        // The camera depth is reused on the backend that rasterized it; the BVH on any
        if let Some(scene) = cached.filter(|scene| scene.view == view && same_device(scene.device.as_ref(), self.depth_device.as_ref())) {
            return Ok((scene.bvh.clone(), scene.depth.clone()));
        }

        let (bvh, depth) = view.visibility(&self.mesh, &self.bvh, cached.map(|scene| (&scene.view, &scene.bvh)), self.depth_device.as_deref())?;
        let depth = Arc::new(depth);
        let device = self.depth_device.clone();
        self.stroke_visibility = Some(StrokeVisibility { mesh_id: self.mesh_id, view, bvh: bvh.clone(), depth: depth.clone(), device });
        Ok((bvh, depth))
    }
}

#[cfg(test)]
mod tests {
    mod counting_device;
    use counting_device::CountingDevice;

    use std::sync::atomic::{AtomicUsize, Ordering};

    use texturecraft_geom::{Mesh, OrbitCamera, primitives};

    use super::*;
    use crate::depth_device::DepthDevice;

    /// Turning GPU compositing on between two strokes of one view rasterizes the camera depth on
    /// the device instead of reusing the CPU's
    #[test]
    fn a_new_depth_backend_rasterizes_the_view_again() {
        let mut session = Session::new_project("depth", primitives::sphere(1.0, 16, 8), "builtin:sphere", None, 128).unwrap();
        let viewport = Vec2::new(128.0, 128.0);
        session.stroke_visibility(viewport).unwrap();
        let device = Arc::new(CountingDevice(AtomicUsize::new(0)));
        session.depth_device = Some(device.clone());
        session.stroke_visibility(viewport).unwrap();
        session.stroke_visibility(viewport).unwrap();
        assert_eq!(device.0.load(Ordering::Relaxed), 1, "rasterized once on the new device, then reused");
    }
}
