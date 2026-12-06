use serde::{Deserialize, Serialize};

/// How overlapping stamps accumulate coverage within a stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u32)]
pub enum StampBlending {
    #[default]
    Normal = 0,
    Lighten = 1,
    Add = 2,
}

impl StampBlending {
    /// Apply the stamp coverage and cap the stroke at full coverage.
    #[inline]
    pub fn accumulate(self, previous: f32, stamp: f32) -> f32 {
        let (previous_weight, stamp_weight) = self.weights(previous, stamp);
        (stamp_weight + previous_weight).min(1.0)
    }

    /// Coverage contributions before clamping, also used to blend carried paint values.
    #[inline]
    pub(crate) fn weights(self, previous: f32, stamp: f32) -> (f32, f32) {
        match self {
            Self::Normal => (previous * (1.0 - stamp), stamp),
            Self::Lighten if stamp > previous => (0.0, stamp),
            Self::Lighten => (previous, 0.0),
            Self::Add => (previous, stamp),
        }
    }
}
