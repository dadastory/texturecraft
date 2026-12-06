/// What a cached map holds, counted in the cache ledger
pub(super) trait CachedBytes {
    fn bytes(&self) -> usize;
}
