/// What a texture set's GPU composite was made from: the mesh, the set's material revision and
/// size, and the environment a lit program read
#[derive(Clone, PartialEq)]
pub(super) struct GpuComposite {
    pub(super) mesh: u64,
    pub(super) revision: u64,
    pub(super) size: (u32, u32),
    /// The environment's name, image and turn, for a program lit by it
    pub(super) environment: Option<(String, usize, f32)>,
    /// Whether the GPU composited the set (false: the GPU refused it, so the CPU composites it)
    pub(super) on_gpu: bool,
}
