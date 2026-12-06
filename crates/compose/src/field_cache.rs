use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use texturecraft_core::BakedMap;
use texturecraft_geom::NO_TRI;

use crate::cache_budget::{CacheLedger, Evict};
use crate::eval::Inputs;
use crate::field_cache_key::FieldCacheKey;
use crate::sampled_map::SampledMap;
use crate::working_field::working_block;

mod field_entry;

use field_entry::FieldEntry;

/// FNV-1a prime for the dense texel scan
const TEXEL_HASH_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const TEXEL_HASH_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Geometry and layout data read by the whole-map generators
pub(crate) fn field_identity(inputs: &Inputs) -> u64 {
    let gbuf = inputs.gbuf;
    let mesh = inputs.mesh;
    let mut hash = DefaultHasher::new();
    (gbuf.width, gbuf.height, gbuf.tri.len(), gbuf.bary.len()).hash(&mut hash);

    // Keep this scan synchronous because Rayon tile plans can share a OnceLock
    let mut texels = TEXEL_HASH_BASIS;
    let mut mix_texel = |value: u32| texels = (texels ^ u64::from(value)).wrapping_mul(TEXEL_HASH_PRIME);
    for (index, &triangle) in gbuf.tri.iter().enumerate() {
        mix_texel(triangle);
        if triangle != NO_TRI
            && let Some(weights) = gbuf.bary.get(index)
        {
            mix_texel(weights[0].to_bits());
            mix_texel(weights[1].to_bits());
        }
    }
    texels.hash(&mut hash);

    mesh.indices.hash(&mut hash);
    mesh.positions.len().hash(&mut hash);
    mesh.positions.iter().for_each(|value| value.to_array().map(f32::to_bits).hash(&mut hash));
    mesh.uvs.len().hash(&mut hash);
    mesh.uvs.iter().for_each(|value| value.to_array().map(f32::to_bits).hash(&mut hash));
    mesh.normals.len().hash(&mut hash);
    mesh.normals.iter().for_each(|value| value.to_array().map(f32::to_bits).hash(&mut hash));

    // Surface interpolation needs tangent slots to exist even when generators do not use the values
    mesh.tangents.len().hash(&mut hash);
    inputs.bounds.0.to_array().map(f32::to_bits).hash(&mut hash);
    inputs.bounds.1.to_array().map(f32::to_bits).hash(&mut hash);
    let set = inputs.project.texture_set(inputs.ts).ok();
    if let Some(set) = set {
        set.material.hash(&mut hash);
        mesh.submeshes.len().hash(&mut hash);
        mesh.submeshes.iter().for_each(|part| (part.material, part.start, part.count).hash(&mut hash));
        set.uv_tiles.hash(&mut hash);
        set.resolution.hash(&mut hash);
        set.resolution_height.hash(&mut hash);
        set.tile_resolutions.hash(&mut hash);
    }

    hash.finish()
}

/// Built fields by what they were built from, most recently used last; the cache ledger evicts them
pub(crate) struct FieldCache {
    entries: LazyLock<Arc<Mutex<Vec<FieldEntry>>>>,
    /// The ledger the entries count in, or the app's when unset
    ledger: Option<Arc<CacheLedger>>,
}

impl FieldCache {
    pub(crate) const fn new() -> FieldCache {
        FieldCache { entries: LazyLock::new(Arc::default), ledger: None }
    }

    /// A cache counting its entries in `ledger` instead of the app's
    #[cfg(test)]
    pub(crate) fn with_ledger(ledger: Arc<CacheLedger>) -> FieldCache {
        FieldCache { entries: LazyLock::new(Arc::default), ledger: Some(ledger) }
    }

    /// Reuse a field keyed by [`field_identity`], the baked maps it reads and its settings.
    /// Run the missing field's parallel build outside the cache lock.
    pub(crate) fn get_or_build(
        &self,
        inp: &Inputs,
        geometry: u64,
        maps: &[BakedMap],
        settings: Vec<u32>,
        build: impl FnOnce((u32, u32)) -> Vec<f32>,
    ) -> Arc<Vec<f32>> {
        let block = working_block(inp);
        let read = maps.iter().filter_map(|map| {
            inp.baked.maps.get(map).map(|data| SampledMap { data: Arc::downgrade(data), baked_size: (inp.baked.resolution, inp.baked.height(*map)) })
        });
        let key = FieldCacheKey { geometry, block, scales: inp.block_scales.clone(), maps: read.collect(), settings };

        // A hit becomes the most recently used entry of all caches
        let (cached, stale) = {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let stale: Vec<_> = entries.extract_if(.., |entry| entry.key.maps.iter().any(|map| map.data.strong_count() == 0)).collect();
            let hit = entries.iter().find(|entry| entry.key == key).map(|entry| {
                entry.ticket.touch();
                entry.field.clone()
            });
            (hit, stale)
        };
        drop(stale);

        if let Some(field) = cached {
            return field;
        }

        let field = Arc::new(build(block));
        let bytes = field.len().saturating_mul(size_of::<f32>());
        let owner: Weak<dyn Evict> = Arc::downgrade(&*self.entries) as Weak<dyn Evict>;
        let ledger = self.ledger.as_ref().unwrap_or_else(|| crate::cache_budget::ledger());
        let replaced = {
            let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
            let replaced = entries.iter().position(|entry| entry.key == key).map(|index| entries.remove(index));
            entries.push(FieldEntry { key, field: field.clone(), ticket: ledger.register(owner, bytes) });
            replaced
        };
        drop(replaced);
        ledger.trim();
        field
    }
}
