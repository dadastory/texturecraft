use std::collections::BTreeMap;

use texturecraft_compose::DisplayKind;

use super::{SeedTile, Tex};

pub(super) struct PendingDisplaySeed {
    pub(super) textures: Vec<Tex>,
    pub(super) answer: std::sync::Mutex<std::sync::mpsc::Receiver<Option<String>>>,
    /// Latest detail upload for each display map and target origin
    pub(super) tiles: BTreeMap<(DisplayKind, u32, u32), SeedTile>,
}
