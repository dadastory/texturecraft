#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct CacheLayout {
    pub(in super::super) extent: (u32, u32),
    pub(in super::super) shift: u32,
    pub(in super::super) padding: u32,
    pub(in super::super) channels: u32,
}
