use std::sync::Arc;

use texturecraft_geom::{Bvh, Mesh};

pub(crate) struct ReplayScene<'a> {
    pub(crate) mesh: &'a Arc<Mesh>,
    pub(crate) bvh: &'a Arc<Bvh>,
    pub(crate) material: usize,
    /// Repaints the strokes on the GPU; None (GPU off or absent) repaints them on the CPU
    pub(crate) brush: Option<&'a dyn crate::brush_device::BrushDevice>,
    /// Renders the replay's camera depth; None renders it in software
    pub(crate) depth: Option<&'a dyn crate::depth_device::DepthDevice>,
}
