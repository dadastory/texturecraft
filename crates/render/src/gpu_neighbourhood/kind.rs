use super::{BOX_KINDS, DISTANCE_KINDS, GATHER_KINDS, WHOLE_SET_KINDS};

/// The stage a filter runs as; the value is `mode.y` in neighbourhood.wgsl. 0-10 are built in,
/// the packages own the ranges above and define their kinds as constants in their own module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kind(pub(crate) u32);

impl Kind {
    pub(super) const BLUR: Self = Self(0);
    pub(super) const SHARPEN: Self = Self(1);
    pub(super) const HIGH_PASS: Self = Self(2);
    pub(super) const BEVEL: Self = Self(3);
    pub(super) const GLOW: Self = Self(4);
    pub(super) const DIRECTIONAL_BLUR: Self = Self(5);
    pub(super) const WARP: Self = Self(6);
    pub(super) const DIRECTIONAL_WARP: Self = Self(7);
    pub(super) const EDGE: Self = Self(8);
    pub(super) const SLOPE_BLUR: Self = Self(9);
    pub(super) const MOSAIC: Self = Self(10);
    /// Test probe of the stage inputs: the input's colour (`input_color_at`) at the texel.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) const INPUT_PROBE: Self = Self(15);

    pub(super) fn box_family(self) -> bool {
        BOX_KINDS.contains(&self.0) || DISTANCE_KINDS.contains(&self.0)
    }

    pub(super) fn gather(self) -> bool {
        GATHER_KINDS.contains(&self.0) || WHOLE_SET_KINDS.contains(&self.0)
    }
}
