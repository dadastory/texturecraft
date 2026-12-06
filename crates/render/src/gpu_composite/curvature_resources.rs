use super::{BTreeMap, CurvatureCache, CurvatureGpu, CurvatureLevels};

pub(super) struct CurvatureResources {
    pub(super) gpu: Option<CurvatureGpu>,
    pub(super) empty: CurvatureLevels,
    pub(super) cache: BTreeMap<usize, CurvatureCache>,
}
