use std::sync::Arc;

use serde::{Deserialize, Serialize};
use texturecraft_paint::Stamp;

use crate::stroke_view::StrokeView;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct WorldPaint {
    pub(crate) view: Arc<StrokeView>,
    pub(crate) dabs: Vec<Stamp>,
    pub(crate) material: usize,
}

impl WorldPaint {
    pub(super) fn valid(&self) -> bool {
        let (width, height) = self.view.size;
        let camera = &self.view.camera;
        width >= 64
            && height >= 64
            && camera.eye().is_finite()
            && camera.view_proj(width as f32 / height.max(1) as f32).is_finite()
            && !self.dabs.is_empty()
            && self.dabs.iter().all(|dab| {
                dab.source.is_none()
                    && dab.center.is_finite()
                    && dab.normal.is_finite()
                    && dab.tangent.is_finite()
                    && dab.bitangent.is_finite()
                    && dab.radius.is_finite()
                    && dab.radius >= 0.0
                    && (0.0..=1.0).contains(&dab.flow)
                    && (0.0..=1.0).contains(&dab.hardness)
                    && (0.05..=4.0).contains(&dab.depth)
                    && dab.world_extent().is_finite()
            })
    }
}
