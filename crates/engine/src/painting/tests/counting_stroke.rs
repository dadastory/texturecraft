use texturecraft_core::Channel;

/// Paints one tile per batch and counts the readbacks of its carried values
pub(super) struct CountingStroke {
    pub(super) appends: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub(super) reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub(super) release_ink: bool,
}

impl crate::brush_device::DeviceStroke for CountingStroke {
    fn append_world(&mut self, _: &[texturecraft_paint::Stamp], _: bool) -> Result<crate::brush_device::BrushTiles, String> {
        self.appends.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok([(0, 0)].into())
    }

    fn append_uv(&mut self, _: &[texturecraft_paint::UvStamp]) -> Result<crate::brush_device::BrushTiles, String> {
        self.appends.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok([(0, 0)].into())
    }

    fn read_alpha(&self, _: &crate::brush_device::BrushTiles) -> Result<texturecraft_texel::TileImage, String> {
        Err("a pickup reads its alpha with its values".into())
    }

    fn release_reader(&self) -> Option<crate::brush_device::AlphaReader> {
        let release_ink = self.release_ink;
        Some(Box::new(move |tiles, copied| {
            let mut alpha = texturecraft_texel::TileImage::new(256, 256, 1);
            if release_ink {
                alpha.set(1, 1, &[u16::MAX]);
            }

            let coordinates: Vec<_> = tiles.iter().copied().collect();
            copied(&alpha, &coordinates);
            Ok(alpha)
        }))
    }

    fn read_projection(&self, _: &crate::brush_device::BrushTiles) -> Result<crate::brush_device::ProjectedTiles, String> {
        Err("nothing projected".into())
    }

    fn read_carried(
        &self,
        _: &crate::brush_device::BrushTiles,
    ) -> Result<(texturecraft_texel::TileImage, std::collections::BTreeMap<Channel, texturecraft_texel::TileImage>), String> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut alpha = texturecraft_texel::TileImage::new(256, 256, 1);
        alpha.set(1, 1, &[u16::MAX]);
        Ok((alpha, Default::default()))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
