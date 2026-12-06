#[derive(Default)]
pub(super) struct WarmWindow {
    pub(super) paint_words: usize,
    pub(super) next: usize,
    pub(super) whole_ready: bool,
    /// The first whole-set stripe still to prepare after earlier stripes stayed in the scratch
    pub(super) whole_next: u32,
    /// The work units of that stripe already done: chunk dispatches, stage filters and result copies
    pub(super) whole_unit: usize,
}

impl WarmWindow {
    pub(super) fn progressed(&self) -> bool {
        self.next > 0 || self.whole_ready || self.whole_next > 0 || self.whole_unit > 0
    }
}
