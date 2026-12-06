use texturecraft_paint::StampSource;

use super::{Dab, GpuBrushStroke, TileDabs, Tiles};

/// Ordinary brush dispatch groups by tile. Smudge reads and deposits one stamp at a time.
pub(super) enum DabBatch {
    Brush { dabs: Vec<Dab>, bins: TileDabs },
    Smudge(Vec<(Dab, Tiles, Option<StampSource>)>),
}

impl DabBatch {
    pub(super) fn new(smudge: bool) -> Self {
        if smudge { Self::Smudge(Vec::new()) } else { Self::Brush { dabs: Vec::new(), bins: TileDabs::new() } }
    }

    pub(super) fn push(&mut self, dab: Dab, tiles: Tiles, source: Option<StampSource>) {
        match self {
            Self::Brush { dabs, bins } => {
                let index = dabs.len() as u32;
                dabs.push(dab);
                for tile in tiles {
                    bins.entry(tile).or_default().push(index);
                }
            }
            Self::Smudge(stamps) => stamps.push((dab, tiles, source)),
        }
    }

    pub(super) fn paint(self, stroke: &mut GpuBrushStroke, uv: bool) -> Result<Tiles, String> {
        match self {
            Self::Brush { dabs, bins } => {
                stroke.dispatch(&bins, &dabs, uv)?;
                Ok(bins.into_keys().collect())
            }
            Self::Smudge(stamps) => {
                let mut touched = Tiles::new();
                for (_, tiles, _) in &stamps {
                    touched.extend(tiles);
                }

                stroke.smudge_stamps(stamps, uv)?;
                Ok(touched)
            }
        }
    }
}
