use super::{CompositeProgram, CompositeRegion, WarmWindow, Weak};

/// Retain the completed parts of one cache capture across frame boundaries.
pub(super) struct WarmCapture {
    pub(super) program: Weak<CompositeProgram>,
    pub(super) region: CompositeRegion,
    pub(super) raw: wgpu::Texture,
    pub(super) bytes: u64,
    pub(super) window: WarmWindow,
}
