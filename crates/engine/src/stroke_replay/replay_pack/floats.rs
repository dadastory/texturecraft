use super::reader::Reader;

/// A stroke's value read for every dab: shared, or one per dab.
pub(crate) enum Floats<'a> {
    Same(f32),
    Each(Reader<'a>),
}
