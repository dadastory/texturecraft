use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlphaControl {
    Seed,
    Scale,
    Density,
    Detail,
    Breakup,
    Count,
    Thickness,
    Softness,
}

impl AlphaControl {
    pub fn key(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::Scale => "scale",
            Self::Density => "density",
            Self::Detail => "detail",
            Self::Breakup => "breakup",
            Self::Count => "count",
            Self::Thickness => "thickness",
            Self::Softness => "softness",
        }
    }

    pub fn whole_number(self) -> bool {
        matches!(self, Self::Seed | Self::Detail | Self::Count)
    }
}
