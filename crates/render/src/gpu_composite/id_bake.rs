use super::{Arc, BakedMap, BakedMaps};

#[derive(Clone, Debug)]
pub(super) struct IdBake {
    pub(super) size: [u32; 2],
    pub(super) data: Arc<Vec<f32>>,
}

impl IdBake {
    pub(super) fn new(baked: &BakedMaps) -> Option<Self> {
        let data = baked.maps.get(&BakedMap::Id)?;
        let height = baked.height(BakedMap::Id);
        (height > 0).then(|| Self { size: [baked.resolution.max(1), height], data: data.clone() })
    }
}
