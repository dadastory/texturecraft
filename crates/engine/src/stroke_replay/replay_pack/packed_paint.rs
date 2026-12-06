use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use texturecraft_core::Channel;

use super::packed_placement::PackedPlacement;

/// One recorded operation, with its brush named by index and its dabs among the packed numbers.
#[derive(Serialize, Deserialize)]
pub(crate) struct PackedPaint {
    pub(crate) brush: usize,
    pub(crate) placement: PackedPlacement,
    pub(crate) values: BTreeMap<Channel, [f32; 3]>,
    pub(crate) mask_value: f32,
    pub(crate) erase: bool,
}
