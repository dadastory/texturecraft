#[cfg(all(test, not(target_arch = "wasm32")))]
use super::{INPUT_PROBE, WHOLE_SET_TEST_REACH};

use super::{BOX_PASSES, ChannelKind, Filter, Kind, StageInputs, box_family, gather, stage_context, supports_built_in};

#[derive(Clone, Copy, Debug)]
pub(crate) struct NeighbourhoodFilter {
    pub(crate) kind: Kind,
    pub(crate) radius: u32,
    pub(crate) opacity: f32,
    pub(crate) amount: f32,
    pub(crate) frequency: f32,
    pub(crate) middle: f32,
    pub(crate) direction: [f32; 2],
    pub(crate) seed: u32,
    /// The packages' words: `params.field_layout.zw` and `params.extra` in WGSL.
    pub(crate) words: [u32; 2],
    pub(crate) extra: [f32; 8],
    /// What the stage filters ([`stage_context`]): `params.stage.x` in WGSL (`stage_context()`).
    pub(crate) context: u32,
}

impl NeighbourhoodFilter {
    /// The source-pixel parameters used by the CPU evaluator at the same working resolution.
    /// A nonpositive radius for an optional effect leaves the incoming field unchanged.
    /// `channel` is what the stage filters (None: a mask, or a caller that only asks whether a
    /// stage exists). None for a filter no stage evaluates. The packages' `new` may also build a
    /// stage for a filter their `supports` rejects: one a lowering queues with
    /// `ProceduralInputs::precede_with_stage` (the Gradient's pre-blur), which never becomes an
    /// effect's own stage.
    pub(crate) fn new(filter: &Filter, resolution: u32, longest_side: u32, opacity: f32, channel: Option<ChannelKind>) -> Option<Self> {
        let signed = channel == Some(ChannelKind::Signed);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if INPUT_PROBE.get() && matches!(filter, Filter::HeightToNormal(_) | Filter::ColorMatch(_)) {
            let stage = StageInputs { resolution, longest_side, opacity, channel };
            return Some(stage.filter(Kind::INPUT_PROBE, 1.0));
        }

        if !supports_built_in(filter) {
            let stage = StageInputs { resolution, longest_side, opacity, channel };
            return box_family::new(filter, stage).or_else(|| gather::new(filter, stage));
        }

        let scale = resolution.max(1) as f32 / 2048.0;
        let radius = |at_2k: f32| (at_2k * scale).max(0.5);
        let mut out = Self {
            kind: Kind::BLUR,
            radius: 1,
            opacity: opacity.clamp(0.0, 1.0),
            amount: 0.0,
            frequency: 0.0,
            middle: if signed { 0.0 } else { 0.5 },
            direction: [0.0; 2],
            seed: 0,
            words: [0; 2],
            extra: [0.0; 8],
            context: stage_context(channel),
        };
        let direction = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [cos, -sin]
        };
        let noise_frequency = |scale: f32| (if scale.is_finite() { scale.clamp(0.01, 1000.0) } else { 1.0 }) / resolution.max(1) as f32;

        // A size over its intensity divider (a divider of 0 counts as 1), as the CPU reads it
        let divided = |size: f32, divider: u16| size / f32::from(divider.max(1));

        let (kind, texels) = match *filter {
            Filter::Blur { radius: r, .. } if r > 0.0 => (Kind::BLUR, radius(r)),
            Filter::Sharpen { amount } => {
                out.amount = amount;
                (Kind::SHARPEN, (1.5 * scale).max(0.75))
            }
            Filter::HighPass { radius: r, .. } => (Kind::HIGH_PASS, radius(r)),
            Filter::Bevel { width, .. } => (Kind::BEVEL, radius(width * 0.5)),
            Filter::Glow { radius: r, amount } => {
                out.amount = amount;
                (Kind::GLOW, radius(r))
            }
            Filter::DirectionalBlur { radius: r, angle } if r > 0.0 => {
                out.direction = direction(angle);
                (Kind::DIRECTIONAL_BLUR, radius(r))
            }
            Filter::Warp { intensity, scale, seed, divider } if intensity > 0.0 => {
                out.frequency = noise_frequency(scale);
                out.seed = seed;
                (Kind::WARP, radius(divided(intensity, divider)))
            }
            Filter::DirectionalWarp { intensity, angle, scale, seed, divider } if intensity > 0.0 => {
                out.frequency = noise_frequency(scale);
                out.direction = direction(angle);
                out.seed = seed;
                (Kind::DIRECTIONAL_WARP, radius(divided(intensity, divider)))
            }
            Filter::EdgeDetect { width } => (Kind::EDGE, radius(width)),
            Filter::SlopeBlur { radius: r, scale, seed, divider } if r > 0.0 => {
                out.frequency = noise_frequency(scale);
                out.seed = seed;
                (Kind::SLOPE_BLUR, radius(divided(r, divider)))
            }
            Filter::Mosaic { size, .. } => (Kind::MOSAIC, radius(size)),
            _ => return None,
        };
        out.kind = kind;
        out.radius = texels.round().clamp(1.0, longest_side.max(1) as f32) as u32;
        Some(out)
    }

    /// Whether the stage runs in the whole-set pre-pass (once per update over the region the
    /// bands read, in stripes) instead of in every band: a package's stage with a large reach
    /// (P4: Bevel, Drop Shadow) or one that needs the whole set (P5: Color Match, Mirror,
    /// Transform). `resolution` is the set's working resolution.
    pub(crate) fn whole_set(self, resolution: u32) -> bool {
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if WHOLE_SET_TEST_REACH.get().is_some_and(|reach| self.reach() >= reach) {
            return true;
        }

        if self.kind.box_family() {
            return box_family::whole_set(self, resolution);
        }

        if self.kind.gather() {
            return gather::whole_set(self, resolution);
        }

        false
    }

    /// Source texels the stage reads around an output texel.
    pub(crate) fn reach(self) -> u32 {
        if self.kind.box_family() {
            return box_family::reach(self);
        }

        if self.kind.gather() {
            return gather::reach(self);
        }

        if self.uses_box() { self.radius.saturating_mul(BOX_PASSES as u32) } else { self.radius.saturating_add(1) }
    }

    /// The working fields its passes use besides the original and the output
    /// (`NeighbourhoodRegion::blur`): two for the box passes and P4's kinds, P5's own count
    /// (`gather::blur_fields`), none for a built-in gather. The whole-set pre-pass gives a stage
    /// only these.
    pub(crate) fn blur_fields(self) -> u32 {
        if self.kind.gather() {
            return gather::blur_fields(self);
        }

        if self.kind.box_family() {
            return box_family::blur_fields(self);
        }

        if self.uses_box() { 2 } else { 0 }
    }

    /// Whether the stage runs the three box passes before its apply pass (`uses_box_kind` in
    /// neighbourhood.wgsl must agree).
    pub(crate) fn uses_box(self) -> bool {
        if self.kind.box_family() {
            return box_family::uses_box(self);
        }

        if self.kind.gather() {
            return gather::uses_box(self);
        }

        matches!(self.kind, Kind::BLUR | Kind::SHARPEN | Kind::HIGH_PASS | Kind::BEVEL | Kind::GLOW)
    }

    pub(crate) fn work_per_texel(self) -> u64 {
        if self.kind.box_family() {
            return box_family::work_per_texel(self);
        }

        if self.kind.gather() {
            return gather::work_per_texel(self);
        }

        // The reads along the line (neighbourhood.wgsl `gathered`)
        let samples = u64::from(texturecraft_compose::eval::line_reads(self.radius as f32));
        match self.kind {
            Kind::DIRECTIONAL_BLUR => 1 + 4 * (2 * samples + 1),
            Kind::SLOPE_BLUR => 5 + 4 * (samples + 1),
            Kind::EDGE => 17,
            Kind::WARP | Kind::DIRECTIONAL_WARP => 9,
            Kind::MOSAIC => 5,
            _ => 8,
        }
    }
}
