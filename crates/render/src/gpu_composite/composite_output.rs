/// Independently submitted viewport work for one texture set.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum CompositeOutput {
    Material,
    Mask,
    Thumbnail,
}
