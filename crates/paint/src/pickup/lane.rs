use std::collections::BTreeMap;

use texturecraft_core::Channel;
use texturecraft_texel::TileImage;

use crate::StampSource;

/// What one symmetry copy of a smudge stroke carries: its own previous stamp and deposits
#[derive(Clone, Debug)]
pub(super) struct Lane {
    pub(super) source: Option<StampSource>,
    pub(super) prev: Option<[f32; 2]>,
    /// Shared coverage for composite and mask pickup.
    pub(super) alpha: Option<TileImage>,
    /// One image per channel for pickups that sample layer coverage.
    pub(super) alphas: BTreeMap<Channel, TileImage>,
    pub(super) values: BTreeMap<Channel, TileImage>,
}
