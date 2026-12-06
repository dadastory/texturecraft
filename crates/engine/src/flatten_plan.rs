//! A layer or folder flatten worked out on the unchanged document, so that several flattens can
//! land in one undo step (see [`crate::layer_ops`]).

use std::collections::BTreeMap;

use texturecraft_compose::eval::{FlatMaskTile, FlatTile};
use texturecraft_core::{Channel, ChannelBlend, Layer};
use texturecraft_formats::DecodedImage;

pub(crate) enum FlattenPlan {
    /// A paint or fill layer (or an instance of one) of texture set `ts` that becomes a plain paint layer holding `tiles`, with the blending of the content it drew
    Layer { ts: usize, layer: Box<Layer>, channels: BTreeMap<Channel, ChannelBlend>, size: (u32, u32), tiles: Vec<FlatTile> },

    /// A folder (or folder instance) of texture set `ts` drawing `drawn`, which a new fill layer reading `images` replaces on screen, with `mask` baked into a painted mask
    Folder { ts: usize, folder: Box<Layer>, drawn: Box<Layer>, size: (u32, u32), images: Vec<(Channel, Vec<u8>, DecodedImage)>, mask: Vec<FlatMaskTile> },
}

impl FlattenPlan {
    /// The set in which a new fill should be selected once the edit succeeds
    pub(crate) fn replacement_set(&self) -> Option<usize> {
        match self {
            Self::Layer { .. } => None,
            Self::Folder { ts, .. } => Some(*ts),
        }
    }

    /// The undo step name of this flatten alone
    pub(crate) fn label(&self) -> &'static str {
        match self {
            FlattenPlan::Layer { .. } => "Flatten layer",
            FlattenPlan::Folder { .. } => "Flatten folder",
        }
    }
}
