use std::sync::Arc;

#[derive(Debug)]
pub(in super::super) struct BelowPlan {
    pub(in super::super) identity: Arc<()>,
    pub(in super::super) cut: u32,
    pub(in super::super) skip_fields: bool,
    pub(in super::super) exact_blend_input: bool,
    pub(in super::super) channels: u32,
    pub(in super::super) words: u32,
}
