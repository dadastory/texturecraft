/// Queue order, from speculative work to the active viewport or brush.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Priority {
    #[default]
    Background,
    Preview,
    Interactive,
}

impl Priority {
    pub(crate) fn for_composite(preview: bool) -> Self {
        if preview { Self::Preview } else { Self::Interactive }
    }
}
