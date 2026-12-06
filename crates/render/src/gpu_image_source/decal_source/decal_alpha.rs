/// One candidate for a frame's alpha image
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DecalAlpha {
    /// A registered image (`MaterialImages::register_image`)
    Image(u32),
    /// One image per UV tile: the offset of its tile-image table (`ProceduralInputs::pack_tile_images`)
    Tiles(u32),
}
