use crate::alphas::{AlphaControl, LibraryAlphaParams};

/// The meaning, range and default of a single library generator control.
#[derive(Clone, Copy, Debug)]
pub struct AlphaOption {
    pub control: AlphaControl,
    pub label: &'static str,
    pub minimum: f32,
    pub maximum: f32,
    pub default: f32,
}

impl AlphaOption {
    pub(crate) const fn new(control: AlphaControl, label: &'static str, minimum: f32, maximum: f32, default: f32) -> Self {
        Self { control, label, minimum, maximum, default }
    }

    pub fn value(self, params: &LibraryAlphaParams) -> f32 {
        let value = params.get(&self.control).copied().filter(|value| value.is_finite()).unwrap_or(self.default);
        let value = value.clamp(self.minimum, self.maximum);
        if self.control.whole_number() { value.round() } else { value }
    }
}
