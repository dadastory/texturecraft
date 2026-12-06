use super::reader::Reader;

/// A stroke's seeds read for every dab: counting up, or one per dab.
pub(crate) enum SeedValues<'a> {
    Counting(u32),
    Each(Reader<'a>),
}
