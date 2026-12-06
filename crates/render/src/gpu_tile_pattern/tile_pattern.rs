use super::{TileGenerator, TileLayout};

#[derive(Debug)]
pub(super) struct TilePattern {
    pub(super) settings: TileGenerator,
    pub(super) seed: u32,
    pub(super) layout: TileLayout,
    pub(super) work_per_sample: u64,
}
