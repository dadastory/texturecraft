use std::sync::Arc;

use texturecraft_paint::BrushSettings;

use super::{
    DabValues, MAGIC, dab_shared::DabShared, index_of, packed_archive::PackedArchive, packed_paint::PackedPaint, packed_placement::PackedPlacement,
    per_dab::PerDab, put_f32, put_world_dab, seeds::Seeds, span::Span,
};
use crate::stroke_replay::{ArchivedTarget, PaintPlacement, RecordedPaint, RecordedUvDab};
use crate::stroke_view::StrokeView;

/// Collects the brushes, views and packed numbers of every operation of one archive.
#[derive(Default)]
pub(crate) struct Packer {
    brushes: Vec<Arc<BrushSettings>>,
    views: Vec<Arc<StrokeView>>,
    blob: Vec<u8>,
}

impl Packer {
    pub(crate) fn pack(&mut self, paint: &RecordedPaint) -> PackedPaint {
        let placement = match &paint.placement {
            PaintPlacement::Uv { samples, dabs } => PackedPlacement::Uv {
                samples: self.span(samples.len(), |blob| samples.iter().flatten().for_each(|value| put_f32(blob, *value))),
                dabs: dabs.as_ref().map(|dabs| {
                    let span = self.span(dabs.len(), |blob| {
                        for RecordedUvDab([u, v, radius, angle, _, _], _) in dabs {
                            [u, v, radius, angle].into_iter().for_each(|value| put_f32(blob, *value));
                        }
                    });
                    let values: Vec<DabValues> = dabs.iter().map(|RecordedUvDab([.., flow, hardness], seed)| (*flow, *hardness, 0.0, *seed)).collect();
                    (span, self.shared(&values))
                }),
            },
            PaintPlacement::World { world } => {
                let view = index_of(&mut self.views, &world.view);
                let dabs = self.span(world.dabs.len(), |blob| world.dabs.iter().for_each(|stamp| put_world_dab(blob, stamp)));
                let values: Vec<DabValues> = world.dabs.iter().map(|stamp| (stamp.flow, stamp.hardness, stamp.depth, stamp.seed)).collect();
                PackedPlacement::World { view, dabs, shared: self.shared(&values), material: world.material }
            }
        };
        let brush = index_of(&mut self.brushes, &paint.settings);
        PackedPaint { brush, placement, values: paint.values.clone(), mask_value: paint.mask_value, erase: paint.erase }
    }

    fn span(&mut self, count: usize, write: impl FnOnce(&mut Vec<u8>)) -> Span {
        let at = self.blob.len() as u64;
        write(&mut self.blob);
        Span { at, count: count as u64 }
    }

    /// Flow, hardness, depth and seed of each dab, kept once when they do not change along the stroke.
    fn shared(&mut self, dabs: &[DabValues]) -> DabShared {
        let mut floats = |pick: fn(&DabValues) -> f32| {
            let first = dabs.first().map(pick).unwrap_or_default();
            if dabs.iter().all(|dab| pick(dab).to_bits() == first.to_bits()) {
                PerDab::Same(first)
            } else {
                PerDab::Each(self.span(dabs.len(), |blob| dabs.iter().for_each(|dab| put_f32(blob, pick(dab)))))
            }
        };
        let (flow, hardness, depth) = (floats(|dab| dab.0), floats(|dab| dab.1), floats(|dab| dab.2));

        let first = dabs.first().map_or(0, |dab| dab.3);
        let seeds = if dabs.iter().enumerate().all(|(index, dab)| dab.3 == first.wrapping_add(index as u32)) {
            Seeds::Counting(first)
        } else {
            Seeds::Each(self.span(dabs.len(), |blob| dabs.iter().for_each(|dab| blob.extend(dab.3.to_le_bytes()))))
        };
        DabShared { flow, hardness, depth, seeds }
    }

    /// The archive file: header, JSON, packed numbers.
    pub(crate) fn finish(self, version: u32, world_mesh: Option<u64>, targets: Vec<ArchivedTarget<PackedPaint>>) -> Result<Vec<u8>, serde_json::Error> {
        let archive = PackedArchive { version, world_mesh, brushes: self.brushes, views: self.views, targets };
        let json = serde_json::to_vec(&archive)?;
        let json_length = (json.len() as u64).to_le_bytes();
        let mut out = self.blob;

        // Prepend the header in the existing buffer so a second full payload is unnecessary
        out.splice(..0, MAGIC.iter().copied().chain(json_length).chain(json));
        Ok(out)
    }
}
