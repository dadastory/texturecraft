use super::*;

/// One window's upload: its offsets and tables, and the tiles the cache does not hold yet
pub(in super::super) struct PaintTilePlan {
    pub(super) header: Vec<u32>,
    pub(super) fresh: Vec<u32>,
    pub(super) added: Vec<(TileData, u32)>,
    pub(super) start: u64,
    pub(super) next: u64,
    /// The cache starts over, in a new buffer of this many words when set
    pub(super) restart: Option<Option<u64>>,
}

impl PaintTilePlan {
    /// Bytes this window writes
    pub(in super::super) fn bytes(&self) -> u64 {
        ((self.header.len() + self.fresh.len()) * 4) as u64
    }
}
