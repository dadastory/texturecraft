/// Lower-layer reuse chosen for a foreground material update.
#[derive(Clone, Copy)]
pub enum MaterialCacheUse {
    Ineligible,
    Cold,
    Partial,
    Covered,
    Suffix,
}
