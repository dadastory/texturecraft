use super::DisplayKind;

/// What a prepared preview reads back
pub(super) enum Output {
    Histogram { color: bool },
    Maps(Vec<DisplayKind>),
    Thumbnail { mask: bool },
}
