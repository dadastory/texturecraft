/// Why an image file of the material was not added
pub(super) enum SkippedImage {
    /// The file cannot be used: the import goes on without it
    Unreadable(String),
    /// The files read so far and this one need more than Max RAM for file work: the import stops
    OverBudget,
}
