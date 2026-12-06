use super::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Params {
    pub(super) dimensions: [u32; 4],
    pub(super) mode: [u32; 4],
    pub(super) level: [u32; 4],
    /// The bake block's width and height, the working block's side and the block columns (0
    /// without tile scales)
    pub(super) block: [u32; 4],
}
