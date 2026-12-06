use texturecraft_compose::DisplayKind;

pub(super) struct SeedTile {
    pub(super) kind: DisplayKind,
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) bytes: Vec<u8>,
    pub(super) shift: u32,
}
