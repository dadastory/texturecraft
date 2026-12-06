use serde::{Deserialize, Serialize};

use super::span::Span;

/// The seeds of a stroke's dabs: counting up from `Counting`, or one per dab.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) enum Seeds {
    Counting(u32),
    Each(Span),
}
