use super::{Pod, SIZES, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Layout {
    pub(super) levels: [[u32; 4]; SIZES],
    pub(super) bake_size: [u32; 4],
}
