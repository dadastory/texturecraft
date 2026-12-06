use super::{ChannelKind, Kind, NeighbourhoodFilter, stage_context};

/// What a package's stage constructor gets: the CPU evaluator's working resolution, the longest
/// side, the effect's opacity and what the stage filters: `channel` is the content channel's
/// kind, None for a mask (and for the callers that only ask whether a stage exists).
#[allow(dead_code)] // Read by the GPU port packages
#[derive(Clone, Copy, Debug)]
pub(crate) struct StageInputs {
    pub(crate) resolution: u32,
    pub(crate) longest_side: u32,
    pub(crate) opacity: f32,
    pub(crate) channel: Option<ChannelKind>,
}

#[allow(dead_code)] // Used by the GPU port packages
impl StageInputs {
    /// Whether the stage filters a signed channel (Height): its high-pass middle is 0.
    pub(crate) fn signed(self) -> bool {
        self.channel == Some(ChannelKind::Signed)
    }

    /// Source texels for a size given at 2048 texels, at least half a texel, as the CPU scales it.
    pub(crate) fn texels_at_2k(self, at_2k: f32) -> f32 {
        (at_2k * (self.resolution.max(1) as f32 / 2048.0)).max(0.5)
    }

    /// A stage of `kind` reaching `texels` (rounded, 1 to the longest side) with neutral settings.
    pub(crate) fn filter(self, kind: Kind, texels: f32) -> NeighbourhoodFilter {
        NeighbourhoodFilter {
            kind,
            radius: texels.round().clamp(1.0, self.longest_side.max(1) as f32) as u32,
            opacity: self.opacity.clamp(0.0, 1.0),
            amount: 0.0,
            frequency: 0.0,
            middle: if self.signed() { 0.0 } else { 0.5 },
            direction: [0.0; 2],
            seed: 0,
            words: [0; 2],
            extra: [0.0; 8],
            context: stage_context(self.channel),
        }
    }
}
