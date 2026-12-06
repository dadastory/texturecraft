use super::{LayerId, SetCompositor};

pub(super) struct MaskPreview {
    pub(super) ts: usize,
    pub(super) layer: LayerId,
    pub(super) compositor: SetCompositor,
}
