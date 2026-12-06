use texturecraft_texel::TileData;

/// One window's upload: offsets, tile tables and tiles that the cache does not hold yet.
pub(super) struct PaintTilePlan {
    pub(super) header: Vec<u32>,
    pub(super) fresh: Vec<u32>,
    pub(super) added: Vec<(TileData, u32)>,
    pub(super) start: u64,
    pub(super) next: u64,
    /// Reset the cache, optionally allocating a buffer of this many words.
    pub(super) restart: Option<Option<u64>>,
}

impl PaintTilePlan {
    /// Bytes this window writes.
    pub(super) fn bytes(&self) -> u64 {
        ((self.header.len() + self.fresh.len()) * 4) as u64
    }
}
