#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct SmudgeUniform {
    pub(super) strength: f32,
    pub(super) isolated: u32,
    pub(super) scalars: u32,
    pub(super) colors: u32,
    pub(super) tile_words: u32,
    /// 1 when every channel weighs its deposits by its source coverage and keeps its own alpha
    pub(super) channel_alphas: u32,
    /// 1 for a clone painted stamp by stamp: it reads the source at `clone_offset`
    pub(super) clone_mode: u32,
    pub(super) clone_offset: [i32; 2],
    pub(super) padding: [u32; 3],
}
