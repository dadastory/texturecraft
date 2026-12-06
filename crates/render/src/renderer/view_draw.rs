/// Work encoded by a viewport preparation, for performance diagnostics.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewDraw {
    ChangedContent,
    ChangedView,
    Accumulating,
    Unchanged,
    Reused,
    Unavailable,
}
