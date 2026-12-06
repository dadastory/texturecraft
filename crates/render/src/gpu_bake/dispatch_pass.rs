use super::Params;

/// One pass over every item: its parameters and the items per dispatch.
pub(super) struct DispatchPass {
    pub(super) params: Params,
    pub(super) items_per_dispatch: usize,
    /// Items per workgroup.
    pub(super) items_per_group: usize,
}
