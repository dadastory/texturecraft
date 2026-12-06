/// `--cache-budget-mib`: a cap on the rebuildable caches in MiB, or None for Auto
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CacheCap(pub(crate) Option<u32>);
