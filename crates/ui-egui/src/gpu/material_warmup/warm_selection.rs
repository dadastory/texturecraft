use super::{Arc, LayerId};

#[derive(Clone, Copy)]
pub(in super::super) struct WarmSelection<'a> {
    pub(in super::super) ts: usize,
    pub(in super::super) layer: LayerId,
    pub(in super::super) identity: &'a Arc<()>,
    pub(in super::super) shift: u32,
    pub(in super::super) memory_budget_mb: u32,
}
