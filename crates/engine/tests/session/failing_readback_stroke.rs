pub(super) struct FailingReadbackStroke {
    pub(super) alpha: bool,
    pub(super) allow_first_projection: std::sync::atomic::AtomicBool,
    pub(super) size: (u32, u32),
}

impl FailingReadbackStroke {
    pub(super) fn tiles(&self) -> texturecraft_engine::brush_device::BrushTiles {
        use texturecraft_engine::texel::TILE;
        (0..self.size.1 / TILE).flat_map(|y| (0..self.size.0 / TILE).map(move |x| (x, y))).collect()
    }
}

impl texturecraft_engine::brush_device::DeviceStroke for FailingReadbackStroke {
    fn append_world(&mut self, _: &[texturecraft_engine::paint::Stamp], _: bool) -> Result<texturecraft_engine::brush_device::BrushTiles, String> {
        Ok(self.tiles())
    }

    fn append_uv(&mut self, _: &[texturecraft_engine::paint::UvStamp]) -> Result<texturecraft_engine::brush_device::BrushTiles, String> {
        Ok(self.tiles())
    }

    fn read_alpha(&self, tiles: &texturecraft_engine::brush_device::BrushTiles) -> Result<texturecraft_engine::texel::TileImage, String> {
        use texturecraft_engine::texel::{TILE_AREA, TileImage};
        if self.alpha {
            return Err("The GPU reported an error in a test".into());
        }

        let mut alpha = TileImage::new(self.size.0, self.size.1, 1);
        for &(x, y) in tiles {
            alpha.set_tile(x, y, Some(std::sync::Arc::new(vec![u16::MAX; TILE_AREA])));
        }
        Ok(alpha)
    }

    fn read_projection(&self, tiles: &texturecraft_engine::brush_device::BrushTiles) -> Result<texturecraft_engine::brush_device::ProjectedTiles, String> {
        use std::sync::atomic::Ordering;
        use texturecraft_engine::texel::TILE_AREA;

        if !self.allow_first_projection.swap(false, Ordering::Relaxed) {
            return Err("The GPU reported an error in a test".into());
        }

        Ok(tiles.iter().map(|&tile| (tile, vec![[1.0; 4]; TILE_AREA])).collect())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
