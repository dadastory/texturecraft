use super::BUDGET;

/// Ends the work budget of `NeighbourhoodGpu::budget` when dropped (also on an early return).
pub(crate) struct BudgetGuard;

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        BUDGET.set(None);
    }
}
