//! A mask on the mask clipboard (see [`crate::mask_clipboard`]).

use texturecraft_core::{LayerId, Mask};
use texturecraft_texel::TileImage;

/// A copied mask: its settings and effects, and the painted pixels of its paint effects by effect id
#[derive(Clone)]
pub struct CopiedMask {
    pub(crate) mask: Mask,
    pub(crate) paint: Vec<(LayerId, TileImage)>,
}
