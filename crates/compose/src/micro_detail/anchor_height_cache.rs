use std::sync::{Arc, Mutex, PoisonError, Weak};

use texturecraft_core::{BakedMap, LayerId};

use super::{AnchorHeights, anchor_entry::AnchorEntry};
use crate::below::StackKey;
use crate::cache_budget::Evict;
use crate::eval::Inputs;

/// Committed anchor heights reused by a session between composites; the cache ledger evicts them
#[derive(Default)]
pub(crate) struct AnchorHeightCache {
    entries: Arc<Mutex<Vec<AnchorEntry>>>,
}

impl AnchorHeightCache {
    pub(crate) fn retain_readers(&self, texture_set: usize, anchors: &[(LayerId, usize)]) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|entry| entry.baked.strong_count() > 0 && (entry.texture_set != texture_set || anchors.contains(&entry.anchor)));
    }

    pub(crate) fn get_or_build(
        &self,
        inputs: &Inputs,
        anchor: (LayerId, usize),
        stack: &Arc<StackKey>,
        build: impl FnOnce() -> AnchorHeights,
    ) -> Arc<AnchorHeights> {
        let baked = [BakedMap::Curvature, BakedMap::AmbientOcclusion].iter().find_map(|map| inputs.baked.maps.get(map)).map(Arc::downgrade);
        let Some(baked) = baked else { return Arc::new(build()) };
        let same_anchor = |entry: &AnchorEntry| entry.texture_set == inputs.ts && entry.anchor == anchor;
        let layout = (inputs.gbuf.width, inputs.gbuf.height);

        {
            let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = entries.iter().find(|entry| {
                same_anchor(entry) && Weak::ptr_eq(&entry.baked, &baked) && &entry.stack == stack && entry.heights.matches_layout(layout, &inputs.block_scales)
            }) {
                entry.ticket.touch();
                return entry.heights.clone();
            }
        }

        // Height construction plans and evaluates the stack in parallel
        let heights = Arc::new(build());
        let owner: Weak<dyn Evict> = Arc::downgrade(&self.entries) as Weak<dyn Evict>;
        let replaced = {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let replaced = entries.iter().position(same_anchor).map(|index| entries.remove(index));
            entries.push(AnchorEntry {
                baked,
                texture_set: inputs.ts,
                anchor,
                stack: stack.clone(),
                heights: heights.clone(),
                ticket: crate::cache_budget::register(owner, heights.bytes()),
            });
            replaced
        };
        drop(replaced);
        crate::cache_budget::trim();
        heights
    }
}
