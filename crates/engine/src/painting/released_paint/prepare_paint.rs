use super::{BTreeMap, BrushTiles, Channel, CommitSource, MaskGray, PaintTarget, PreparedPaint, Staging};

pub struct PreparePaint {
    pub(super) reader: crate::brush_device::AlphaReader,
    pub(super) tiles: BrushTiles,
    pub(super) id: u64,
    pub(super) target: PaintTarget,
    pub(super) pixels: texturecraft_compose::PixelStore,
    pub(super) values: BTreeMap<Channel, [f32; 3]>,
    pub(super) gray: MaskGray,
    pub(super) opacity: f32,
    pub(super) erase: bool,
}

impl PreparePaint {
    pub fn run(self) -> std::result::Result<PreparedPaint, String> {
        let mut staging = Staging::default();
        let mut dirty = BrushTiles::new();
        let alpha = (self.reader)(&self.tiles, &mut |alpha, coordinates| {
            let tiles: BrushTiles = coordinates.iter().copied().filter(|&(x, y)| alpha.is_allocated(x, y)).collect();
            let source = CommitSource {
                alpha,
                tiles: &tiles,
                opacity: self.opacity,
                erase: self.erase,
                per_texel: None,
                carried: None,
                carried_alpha: None,
                carried_mask: None,
            };
            match self.target {
                PaintTarget::Layer(id) => staging.stage_layer(&self.pixels, id, &self.values, &source),
                PaintTarget::Mask(id) => staging.stage_mask(&self.pixels, id, &self.gray, &source),
            }
            dirty.extend(tiles);
        })?;
        Ok(PreparedPaint { id: self.id, alpha, dirty, staging })
    }
}
