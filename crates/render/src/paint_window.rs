//! Packed 16-bit project tiles and the lookup table for a window of their atlas.

use texturecraft_texel::{TILE, TILE_AREA, TileImage};

mod composite_paint_window;
mod tile_window;

pub(crate) use composite_paint_window::CompositePaintWindow;
pub(crate) use tile_window::TileWindow;

const COMPOSITE_IMAGE_WORDS: usize = 6;
