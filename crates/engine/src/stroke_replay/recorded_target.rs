use super::{RecordedPaint, images};
use std::sync::Arc;
use texturecraft_compose::{PaintTarget, PixelStore};
use texturecraft_core::Channel;
use texturecraft_texel::TileIdentity;

#[derive(Clone, Debug)]
pub(super) struct RecordedTarget {
    pub(super) operations: Arc<Vec<Arc<RecordedPaint>>>,
    pub(super) world_material: Option<usize>,
    /// The complete raster result. A write by another tool breaks this identity even if that
    /// tool doesn't know about the journal.
    pub(super) output: Vec<(Option<Channel>, TileIdentity)>,
}

impl RecordedTarget {
    pub(super) fn describes(&self, target: PaintTarget, pixels: &PixelStore) -> bool {
        let mut output = self.output.iter();
        images(target, pixels).all(|(channel, img)| output.next().is_some_and(|(expected, identity)| *expected == channel && img.matches_identity(identity)))
            && output.next().is_none()
    }
}
