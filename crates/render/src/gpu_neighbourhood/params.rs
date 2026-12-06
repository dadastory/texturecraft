use super::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Params {
    pub(super) rect: [u32; 4],
    pub(super) buffers: [u32; 4],
    pub(super) mode: [u32; 4],
    pub(super) weights: [f32; 4],
    pub(super) direction: [f32; 4],
    pub(super) field_layout: [u32; 4],
    pub(super) extra: [f32; 8],
    pub(super) stage: [u32; 4],
    pub(super) bounds: [i32; 4],
}
