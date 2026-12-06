use serde::{Deserialize, Serialize};

use super::span::Span;

/// A value every dab of a stroke shares, or the span of one value per dab.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) enum PerDab {
    Same(f32),
    Each(Span),
}
