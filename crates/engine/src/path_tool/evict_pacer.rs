use super::{Snap, TileImage, evict};

/// Runs [`evict`] only when the snapshots may have outgrown what the caches can take. `evict`
/// charges every kept snapshot, so calling it after each appended path made a repaint of n paths
/// cost n scans of up to n snapshots. A snapshot differs from the one before it only in the tiles
/// its path painted, so those tiles bound what it adds: `held` is an upper bound on the bytes
/// charged, and the scan runs once it passes `limit` (then `held` is exact again).
pub(super) struct EvictPacer {
    pub(super) held: usize,
    limit: usize,
}

impl EvictPacer {
    /// Scan the snapshots kept from the previous repaint once, keeping what the cache ledger can
    /// take beside the others (`counted`: what the previous snapshots already count in it).
    pub(super) fn start(snaps: &mut [Option<Snap>], edited: usize, counted: usize) -> Self {
        Self::within(snaps, edited, counted.saturating_add(texturecraft_compose::cache_budget::headroom()))
    }

    /// Scan the snapshots once, keeping them within `limit` bytes
    pub(super) fn within(snaps: &mut [Option<Snap>], edited: usize, limit: usize) -> Self {
        Self { held: evict(snaps, limit, edited), limit }
    }

    /// A snapshot was appended after a path that painted `tiles` tile positions of `state`'s images.
    pub(super) fn appended(&mut self, snaps: &mut [Option<Snap>], edited: usize, state: &Snap, tiles: usize) {
        let tile_bytes: usize = state.values().map(|image| texturecraft_texel::TILE_AREA * image.comps() * 2).sum();

        // The new snapshot may also own a table per image (a write after the clone copies it)
        let table_bytes: usize = state.values().map(TileImage::table_bytes).sum();
        self.held = self.held.saturating_add(tiles.saturating_mul(tile_bytes)).saturating_add(table_bytes);
        if self.held > self.limit {
            self.held = evict(snaps, self.limit, edited);
        }
    }
}
