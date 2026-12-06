use super::{BTreeMap, OrbitCamera};

#[derive(Clone, PartialEq)]
pub(super) struct CameraKey {
    pub(super) camera: OrbitCamera,
    pub(super) viewport: [u32; 2],
    pub(super) mesh: u64,
    pub(super) size: (u32, u32),
    pub(super) shift: u32,
    pub(super) material: usize,
    pub(super) visible: BTreeMap<usize, bool>,
}
