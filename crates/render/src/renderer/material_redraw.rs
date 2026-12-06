use super::Tex;

/// Destination maps for an interactive full redraw. The previous material remains
/// visible until every strip of this revision is ready. Dropping the job cancels it.
/// After running out of GPU memory, the strips draw into the displayed maps instead:
/// dropping it then leaves older rows below the drawn ones ([`Self::shows_partial_rows`]).
#[derive(Default)]
pub struct MaterialRedraw {
    pub(super) maps: Vec<Tex>,
    pub(super) next_row: u32,
    pub(super) submission: Option<wgpu::SubmissionIndex>,
    pub(super) in_place: bool,
    pub(super) displayed_rows_written: bool,
}

impl MaterialRedraw {
    /// Rows submitted to the staged maps. The viewport switches to them on completion,
    /// or shows each strip at once when it draws into the displayed maps.
    pub fn completed_rows(&self) -> u32 {
        self.next_row
    }

    /// Whether the displayed maps hold some rows of this redraw next to older ones.
    pub fn shows_partial_rows(&self) -> bool {
        self.displayed_rows_written
    }

    /// A redraw that has drawn its first `rows` into the displayed maps.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drawn_in_place(rows: u32) -> Self {
        Self { in_place: true, next_row: rows, displayed_rows_written: rows != 0, ..Self::default() }
    }
}
