use bytemuck::{Pod, Zeroable};

/// `Params` of bake.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub(super) struct Params {
    pub(super) count: u32,
    pub(super) offset: u32,
    pub(super) kind: u32,
    pub(super) rays: u32,
    pub(super) dmax: f32,
    pub(super) eps: f32,
    pub(super) cos_max: f32,
    pub(super) sin_max: f32,
    pub(super) flags: u32,
    pub(super) root: u32,
    /// Threads per query (hemisphere).
    pub(super) lanes: u32,
    /// First result row of the pass.
    pub(super) out: u32,
    pub(super) min_distance: f32,
    pub(super) attenuation: u32,
    pub(super) ground_height: f32,
    pub(super) backface_mode: u32,
}
