#[derive(Clone, Copy, Default)]
pub(in super::super) struct CompositeAvailability {
    pub(in super::super) reason: &'static str,
    /// An auxiliary view temporarily replaces the material display.
    pub(in super::super) temporarily_hidden: bool,
}
