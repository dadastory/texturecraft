use serde::{Deserialize, Serialize};

use super::{dab_shared::DabShared, span::Span};

/// Where an operation painted: its UV samples and dabs, or its world dabs with the index of their view.
#[derive(Serialize, Deserialize)]
pub(crate) enum PackedPlacement {
    Uv { samples: Span, dabs: Option<(Span, DabShared)> },
    World { view: usize, dabs: Span, shared: DabShared, material: usize },
}
