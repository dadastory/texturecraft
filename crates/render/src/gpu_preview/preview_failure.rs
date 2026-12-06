/// Why a preview did not composite on the GPU
#[derive(Debug, PartialEq, Eq)]
pub enum PreviewFailure {
    /// The GPU compositor cannot take this material (the preview composites on the CPU)
    Refused(String),
    /// The GPU reported an error (after one retry when it ran out of memory)
    Device(String),
    /// The caller cancelled the preview before it composited
    Cancelled,
}
