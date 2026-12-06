pub(super) struct IdleStroke;

impl crate::brush_device::DeviceStroke for IdleStroke {
    fn append_world(&mut self, _: &[texturecraft_paint::Stamp], _: bool) -> Result<crate::brush_device::BrushTiles, String> {
        Ok(Default::default())
    }

    fn append_uv(&mut self, _: &[texturecraft_paint::UvStamp]) -> Result<crate::brush_device::BrushTiles, String> {
        Ok(Default::default())
    }

    fn read_alpha(&self, _: &crate::brush_device::BrushTiles) -> Result<texturecraft_texel::TileImage, String> {
        Err("nothing painted".into())
    }

    fn read_projection(&self, _: &crate::brush_device::BrushTiles) -> Result<crate::brush_device::ProjectedTiles, String> {
        Err("nothing projected".into())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
