//! Keep the device preview visible while a worker prepares a regular paint stroke for the document.

use super::*;
use texturecraft_texel::TileImage;

mod prepare_paint;
pub use prepare_paint::PreparePaint;

mod prepared_paint;
pub use prepared_paint::PreparedPaint;

impl Session {
    pub fn releasing_stroke(&self) -> Option<u64> {
        self.stroke.as_ref().filter(|s| s.releasing).map(|s| s.display_id)
    }

    pub fn prepare_paint_release(&mut self) -> Option<PreparePaint> {
        let stroke = self.stroke.as_mut()?;
        if stroke.releasing || stroke.stencil.is_some() || stroke.canvas.pickup.is_some() || stroke.device_error.is_some() || stroke.canvas.dirty.is_empty() {
            return None;
        }

        let target = stroke.target?;
        let reader = stroke.device.as_ref()?.release_reader()?;
        let mut pixels = texturecraft_compose::PixelStore::default();
        match target {
            PaintTarget::Layer(layer) => {
                for channel in texturecraft_paint::commit::commit_channels(&self.doc.pixels, layer, &stroke.values, stroke.erase) {
                    if let Some(image) = self.doc.pixels.layer(layer, channel) {
                        pixels.layers.insert((layer, channel), image.clone());
                    }
                }
            }
            PaintTarget::Mask(effect) => {
                if let Some(mask) = self.doc.pixels.masks.get(&effect) {
                    pixels.masks.insert(effect, mask.clone());
                }
            }
        }

        let task = PreparePaint {
            id: stroke.display_id,
            target,
            reader,
            tiles: stroke.canvas.dirty.clone(),
            pixels,
            values: stroke.values.clone(),
            gray: stroke.mask_gray.clone(),
            opacity: stroke.stroke.settings.opacity,
            erase: stroke.erase,
        };
        stroke.releasing = true;
        Some(task)
    }

    pub fn finish_paint_release(&mut self, paint: PreparedPaint) -> Result<()> {
        let Some(stroke) = self.stroke.as_mut().filter(|s| s.releasing && s.display_id == paint.id) else {
            return Err(EngineError::Other("The released paint stroke is no longer active.".into()));
        };

        if paint.dirty.is_empty() {
            self.cancel_stroke();
            return Ok(());
        }

        // The staging and undo snapshot describe the document before the intervening edit
        if self.save_revision != stroke.start_save_revision {
            self.cancel_stroke();
            return Err(EngineError::Other("The document changed while the paint stroke was being recorded.".into()));
        }

        stroke.releasing = false;
        stroke.device = None;
        stroke.canvas.alpha = paint.alpha;
        stroke.canvas.dirty = paint.dirty;
        stroke.display_tiles.extend(&stroke.canvas.dirty);
        stroke.staging = paint.staging;
        self.end_stroke_with(None)
    }
}
