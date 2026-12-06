use std::sync::Weak;

use crate::tile::TileData;

/// Identity of a sparse image's current tile table, without retaining its pixels.
#[derive(Clone, Debug)]
pub struct TileIdentity(pub(crate) Weak<Vec<Option<TileData>>>);
