use super::{Arc, BAKE_MAPS, BAKE_ROW_MAPS, BakedMap, BakedMaps, SEPARATE_MAPS, SEPARATE_ORDER};

#[derive(Debug)]
pub(super) struct BakedInputs {
    pub(super) width: u32,
    /// The maps' common height; with maps of different heights ([`Self::separate`]) the
    /// Curvature's, else the first baked map's
    pub(super) height: u32,
    pub(super) maps: [Option<Arc<Vec<f32>>>; BAKE_MAPS.len()],
    /// The second row block's maps ([`BAKE_ROW_MAPS`]), only in programs that read them
    pub(super) rows: [Option<Arc<Vec<f32>>>; BAKE_ROW_MAPS.len()],
    /// P8: each map's height in texels, [`BAKE_MAPS`] then [`BAKE_ROW_MAPS`] (0 where not baked)
    pub(super) heights: [u32; SEPARATE_MAPS],
}

impl BakedInputs {
    /// The bakes a program reads: the built-in maps, and with `rows` the second row block's. Maps
    /// of different heights each keep their own (P8, [`Self::separate`]).
    pub(super) fn new(baked: &BakedMaps, rows: bool) -> Result<Option<Self>, &'static str> {
        let present = |map: &BakedMap| baked.maps.get(map).filter(|data| !data.is_empty()).cloned();
        let maps = BAKE_MAPS.map(|map| present(&map));
        let rows = BAKE_ROW_MAPS.map(|map| present(&map).filter(|_| rows));
        let all = BAKE_MAPS.iter().zip(&maps).chain(BAKE_ROW_MAPS.iter().zip(&rows));
        let Some(first) = all.clone().find_map(|(&map, data)| data.as_ref().map(|_| map)) else { return Ok(None) };
        if baked.resolution == 0 || all.clone().any(|(&map, data)| data.is_some() && baked.height(map) == 0) {
            return Err("A baked map has no whole row of texels and uses CPU compositing.");
        }

        let mut heights = [0; SEPARATE_MAPS];
        for (height, (&map, data)) in heights.iter_mut().zip(all) {
            *height = if data.is_some() { baked.height(map) } else { 0 };
        }
        let curvature = baked.height(BakedMap::Curvature);
        let height = if maps[2].is_some() && curvature != 0 { curvature } else { baked.height(first) };
        Ok(Some(Self { width: baked.resolution, height, maps, rows, heights }))
    }

    /// Row blocks of the bake texture: the built-in maps', and the second block's when a map of it is baked
    pub(super) fn blocks(&self) -> u32 {
        if self.rows.iter().any(Option::is_some) { 2 } else { 1 }
    }

    /// The band uniform's bake words (`params.id_bake.zw`): rows per block (0: one block, the
    /// whole texture; the Curvature's rows with maps of different heights) and the second
    /// block's presence bits
    pub(super) fn uniform_words(&self) -> [u32; 2] {
        let present = self.rows.iter().enumerate().filter(|(_, data)| data.is_some()).fold(0, |bits, (index, _)| bits | 1 << index);
        [if self.blocks() > 1 || self.separate() { self.height } else { 0 }, present]
    }

    /// P8: whether the baked maps have different heights. Each height's maps then take rows of
    /// their own, with a header row after them ([`Self::separate_layout`]).
    pub(super) fn separate(&self) -> bool {
        let mut heights = self.heights.iter().filter(|&&height| height != 0);
        let first = heights.next();
        heights.any(|height| Some(height) != first)
    }

    /// P8: the rows of baked maps of different heights: each map's first row and height
    /// ([`BAKE_MAPS`] then [`BAKE_ROW_MAPS`], no rows where not baked), and the header row after
    /// them. The built-in maps of one height share rows, the row maps of one height too.
    pub(super) fn separate_layout(&self) -> ([[u32; 2]; SEPARATE_MAPS], u32) {
        let mut groups: Vec<((bool, u32), u32)> = Vec::new();
        let mut next = 0u32;
        let mut entries = [[0; 2]; SEPARATE_MAPS];
        for index in SEPARATE_ORDER {
            let height = self.heights[index];
            if height == 0 {
                continue;
            }

            let key = (index >= BAKE_MAPS.len(), height);
            let first = match groups.iter().find(|(group, _)| *group == key) {
                Some(&(_, first)) => first,
                None => {
                    groups.push((key, next));
                    next = next.saturating_add(height);
                    next - height
                }
            };
            entries[index] = [first, height];
        }
        (entries, next)
    }
}
