//! A renderer can rasterize the paint camera's depth on the GPU without the engine depending on wgpu.

use texturecraft_geom::{Mesh, OrbitCamera};
use texturecraft_paint::EyeDepth;

pub trait DepthDevice: Send + Sync {
    /// [`EyeDepth::rasterize`] of `mesh` seen by `camera` at `size` (width, height): only the
    /// triangles `include` accepts, and the nearest triangle per pixel when `record_triangles`.
    /// The device's error when it reports one or cannot take the raster (a limit).
    fn eye_depth(
        &self,
        mesh: &Mesh,
        camera: &OrbitCamera,
        size: (u32, u32),
        record_triangles: bool,
        include: &dyn Fn(usize) -> bool,
    ) -> Result<EyeDepth, String>;
}

/// The camera's depth from `device`, or from the software raster without one (GPU compositing
/// off, or no GPU). The device's error is returned, not redone in software.
pub(crate) fn eye_depth(
    device: Option<&dyn DepthDevice>,
    mesh: &Mesh,
    camera: &OrbitCamera,
    (width, height): (u32, u32),
    record_triangles: bool,
    include: &dyn Fn(usize) -> bool,
) -> Result<EyeDepth, String> {
    match device {
        Some(device) => device.eye_depth(mesh, camera, (width, height), record_triangles, include),
        None => EyeDepth::try_rasterize(mesh, camera, width, height, record_triangles, include),
    }
}

#[cfg(test)]
mod tests {
    mod counting_device;
    use counting_device::CountingDevice;
    mod failing_device;
    use failing_device::FailingDevice;

    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use texturecraft_geom::glam::Vec2;
    use texturecraft_geom::{Bvh, primitives};

    use super::*;
    use crate::stroke_view::StrokeView;

    /// A device error reaches the caller: the software raster does not stand in for the GPU
    #[test]
    fn a_depth_device_error_is_returned_not_rasterized_in_software() {
        let mesh = primitives::sphere(1.0, 16, 8);
        let bvh = Arc::new(Bvh::new(&mesh));
        let view = StrokeView::with_hidden_materials(OrbitCamera::default(), Vec2::new(64.0, 64.0), BTreeSet::new());

        let result = view.visibility(&mesh, &bvh, None, Some(&FailingDevice));

        assert_eq!(result.err().as_deref(), Some("The GPU reported an error in a test"));
    }

    /// A stroke's visibility asks the depth device for the camera's depth, with and without
    /// hidden materials
    #[test]
    fn stroke_visibility_rasterizes_on_the_depth_device() {
        let mesh = primitives::sphere(1.0, 16, 8);
        let bvh = Arc::new(Bvh::new(&mesh));
        let device = CountingDevice(AtomicUsize::new(0));
        for hidden in [BTreeSet::new(), BTreeSet::from([3])] {
            let view = StrokeView::with_hidden_materials(OrbitCamera::default(), Vec2::new(256.0, 256.0), hidden);
            view.visibility(&mesh, &bvh, None, Some(&device)).unwrap();
        }
        assert_eq!(device.0.load(Ordering::Relaxed), 2);
    }
}
