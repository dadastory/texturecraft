use super::SelectedPairs;
use super::exact_sources::ExactSources;

/// What one seam copy needs: the pairs to copy and the buffers they read and write
pub(super) struct SeamUpdate {
    pub(super) selected: SelectedPairs,
    pub(super) pairs: wgpu::Buffer,
    pub(super) values: wgpu::Buffer,
    /// The sources' full-resolution composite, for a reduced display
    pub(super) exact: Option<ExactSources>,
}
