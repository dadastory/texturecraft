//! The atlas of a UV-tiled texture set as the GPU program reads it (P8, `gpu_composite_udim.rs`).

use texturecraft_core::{TextureSet, TileGrid};

#[path = "gpu_composite_udim_layout/udim_layout.rs"]
mod udim_layout;

pub(crate) use udim_layout::UdimLayout;
