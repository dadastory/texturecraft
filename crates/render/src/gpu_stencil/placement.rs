use super::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Placement {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) center_half: [f32; 4],
    pub(super) rotation_flags: [f32; 4],
}
