use super::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Dab {
    pub(super) center: [f32; 4],
    pub(super) normal: [f32; 4],
    pub(super) tangent: [f32; 4],
    pub(super) bitangent: [f32; 4],
    pub(super) seed: u32,
    pub(super) padding: [u32; 3],
    /// A symmetry copy's source origin with w 1, zero for any other dab.
    pub(super) source: [f32; 4],
    /// The columns of the copy's `StampSource::to_source`.
    pub(super) to_source: [[f32; 4]; 3],
}
