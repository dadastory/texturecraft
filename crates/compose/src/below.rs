//! A per-tile cache of everything in a stack but one "hot" layer (the layer being painted or
//! edited), so recompositing a tile only evaluates that layer. Per texel it holds the stack
//! accumulated before the hot layer at each nesting level (inside its folders) and a tape of
//! what the layers above it contribute (masks, content values and coverage, none of which read
//! the stack), so the blends above are replayed instead of evaluated. The cache is keyed by
//! everything the cached part reads; any change to it empties the cache, so results are always
//! identical to a full evaluation.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Weak};

use texturecraft_core::project::MAX_DEPTH;
use texturecraft_core::{BakedMap, Channel, EffectKind, Filter, Layer, LayerId, LayerKind, Project, Source, TextureSet};
use texturecraft_geom::Mesh;
use texturecraft_texel::TileImage;

use crate::cache_budget::LedgerShare;
use crate::eval::{Inputs, PaintTarget, lights_material};
use crate::held_fields::HeldFields;
use crate::image_identity::ImageIdentity;
use crate::store::{BakedMaps, ImageStore, PixelStore};

/// See the module docs. One per texture set.
#[derive(Debug)]
pub struct BelowCache {
    mesh: Weak<Mesh>,
    borrowed_mesh_key: Option<u64>,
    hot: Option<LayerId>,
    key: Option<StackKey>,
    /// Tiles with the stamp of their last use.
    tiles: HashMap<(u32, u32), (u64, Vec<Band>)>,
    /// Uses, oldest first (eviction beyond the budget); entries a later use superseded are
    /// skipped.
    order: VecDeque<((u32, u32), u64)>,
    clock: u64,
    bytes: usize,
    /// A fixed byte limit; unset, the cache may grow by what the cache ledger can still take
    /// ([`BelowCache::limit`]), and the least recently used tiles are dropped beyond it.
    pub budget: Option<usize>,
    /// The tiles' bytes counted in the cache ledger, which empties the cache when memory gets tight
    ledger: LedgerShare,
    /// Nesting levels of the path to the hot layer (at least 1).
    levels: usize,
    /// Tiles of the whole pass a caller splits into several composites (0: each composite is a
    /// pass). A pass larger than the cache records only what fits.
    pub pass: usize,
    /// Tiles the caller composites next in this pass, after those of the coming composite (empty: none, or a pass that is one
    /// composite). A stack with neighbourhood filters then filters the coming tiles and these at once and keeps the result for
    /// the composites that follow, instead of filtering each small chunk's surroundings again.
    pub ahead: Vec<(u32, u32)>,
    pub(crate) held: Option<HeldFields>,
    /// When the cache was last used before the composite in progress ([`CacheLedger::age`]):
    /// caches nothing has read since then are room it may grow into. An evicted cache keeps the
    /// age it had, so the caches that pushed it out keep their room; None until its first use.
    ///
    /// [`CacheLedger::age`]: crate::cache_budget::CacheLedger::age
    colder_than: Option<u64>,
}

impl Default for BelowCache {
    fn default() -> Self {
        BelowCache {
            mesh: Weak::new(),
            borrowed_mesh_key: None,
            hot: None,
            key: None,
            tiles: HashMap::new(),
            order: VecDeque::new(),
            clock: 0,
            colder_than: None,
            bytes: 0,
            budget: None,
            ledger: LedgerShare::default(),
            levels: 1,
            pass: 0,
            ahead: Vec::new(),
            held: None,
        }
    }
}

/// The cached part of one band of rows of a tile: which nesting levels it stores the stack of,
/// then covered texel after covered texel the stack before the path layer at those levels and
/// what the layers above the hot layer contribute (see the module docs).
pub(crate) type Band = Vec<f32>;

fn band_bytes(b: &Band) -> usize {
    b.len() * std::mem::size_of::<f32>()
}

/// One nesting level of the path from the top of a stack to the hot layer (top level first):
/// the layers drawn before the path layer, the path layer (a folder holding the hot layer, or
/// the layer drawing the hot layer on the last level) and the layers drawn after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Level {
    pub below: Vec<LayerId>,
    pub at: LayerId,
    pub above: Vec<LayerId>,
}

/// Everything compositing `roots` of a texture set reads: equal keys composite identically.
/// Pixels are compared by tile identity (copy-on-write), so building and comparing keys is cheap.
#[derive(Debug, PartialEq)]
pub struct StackKey {
    /// The texture set without its name, description, stack and bake settings.
    set: TextureSet,
    roots: Vec<LayerId>,
    /// The layers drawn, without names and other display-only fields.
    layers: Vec<Layer>,
    pixels: BTreeMap<(LayerId, Option<Channel>), Shared>,
    baked: (u32, Vec<(BakedMap, usize)>),
    images: Vec<(String, ImageIdentity)>,
    /// The viewport environment, its rotation (bits) and its image when it is an imported one, where Baked Lighting Environment lights with them
    environment: Option<(String, u32, Option<ImageIdentity>)>,
}

impl StackKey {
    /// The key of `roots` (layers of a texture set, bottom → top) and their effects.
    pub fn new(
        project: &Project,
        pixels: &PixelStore,
        baked: &BakedMaps,
        images: &ImageStore,
        texture_set_index: usize,
        roots: &[LayerId],
    ) -> Option<StackKey> {
        StackKey::of_tree(project, pixels, baked, images, texture_set_index, roots.to_vec(), &project.render_tree(roots))
    }

    /// The key of the layers in `render_tree` (and their effects), drawn as `roots` arrange them.
    fn of_tree(
        project: &Project,
        pixels: &PixelStore,
        baked: &BakedMaps,
        images: &ImageStore,
        texture_set_index: usize,
        roots: Vec<LayerId>,
        render_tree: &BTreeSet<LayerId>,
    ) -> Option<StackKey> {
        let mut set = project.texture_set(texture_set_index).ok()?.clone();
        set.name.clear();
        set.description.clear();
        set.stack.clear();
        set.bake = Default::default();

        let effect_ids: BTreeSet<LayerId> = render_tree.iter().filter_map(|id| project.layers.get(id)).flat_map(effect_ids).collect();
        let owners = render_tree.union(&effect_ids).copied();
        let mut pixel_handles = BTreeMap::new();
        let subtree_channels = render_tree.len().saturating_add(effect_ids.len()).saturating_mul(Channel::ALL.len());

        // Walking a hash table visits empty buckets too: scan only when it is smaller than the subtree's possible channels
        if pixels.layers.capacity() < subtree_channels {
            for (&(id, channel), image) in &pixels.layers {
                if render_tree.contains(&id) || effect_ids.contains(&id) {
                    pixel_handles.insert((id, Some(channel)), Shared(image.clone()));
                }
            }
        } else if !pixels.layers.is_empty() {
            for id in owners.clone() {
                for channel in Channel::ALL {
                    if let Some(image) = pixels.layer(id, channel) {
                        pixel_handles.insert((id, Some(channel)), Shared(image.clone()));
                    }
                }
            }
        }

        if !pixels.masks.is_empty() {
            for id in owners {
                if let Some(image) = pixels.masks.get(&id) {
                    pixel_handles.insert((id, None), Shared(image.clone()));
                }
            }
        }

        let mut referenced_images = BTreeSet::new();
        if !images.is_empty() {
            let mut record_image_name = |name: &str| {
                if let Some((name, _)) = images.get_key_value(name) {
                    referenced_images.insert(name);
                }
            };
            for layer in render_tree.iter().filter_map(|id| project.layers.get(id)) {
                if let LayerKind::Fill(fill) = &layer.kind {
                    fill.sources.values().flat_map(Source::images).for_each(&mut record_image_name);
                }
                for effect in layer.mask.iter().flat_map(|mask| &mask.effects).chain(&layer.content_effects) {
                    // A filter's image inputs, also one its mode leaves unread: that only empties the cache more often
                    effect.inputs.values().flat_map(Source::images).for_each(&mut record_image_name);
                    match &effect.kind {
                        EffectKind::Fill { source, .. } => source.images().into_iter().for_each(&mut record_image_name),
                        EffectKind::Material(fill) => fill.sources.values().flat_map(Source::images).for_each(&mut record_image_name),
                        EffectKind::Generator(generator) => generator.sources().flat_map(Source::images).for_each(&mut record_image_name),
                        EffectKind::ColorSelection(selection) => selection.id_map.iter().for_each(|name| record_image_name(name)),
                        _ => {}
                    }
                }
            }
        }

        let image_identities =
            referenced_images.into_iter().filter_map(|name| images.get(name).map(|image| (name.clone(), ImageIdentity::new(image)))).collect();

        let lit = render_tree
            .iter()
            .filter_map(|id| project.layers.get(id))
            .flat_map(|layer| layer.content_effects.iter())
            .any(|effect| matches!(effect.kind, EffectKind::Filter(Filter::EnvironmentLighting { .. })));
        let environment = lit.then(|| {
            let image = project.display.environment_resource().and_then(|name| images.get(name)).map(ImageIdentity::new);
            (project.display.environment.clone(), project.display.env_rotation.to_bits(), image)
        });

        Some(StackKey {
            set,
            roots,
            layers: render_tree.iter().filter_map(|id| project.layers.get(id)).map(render_view).collect(),
            pixels: pixel_handles,
            baked: (baked.resolution, baked.maps.iter().map(|(map, data)| (*map, Arc::as_ptr(data) as usize)).collect()),
            images: image_identities,
            environment,
        })
    }
}

impl StackKey {
    /// The tiles whose pixels differ between `self` and `other` when nothing but painted pixels
    /// changed. A changed input on another grid or a different stack requires a full composite.
    pub fn changed_tiles(&self, other: &StackKey) -> Option<BTreeSet<(u32, u32)>> {
        self.changed_paint(other).map(|targets| targets.into_values().flatten().collect())
    }

    /// Changed source tiles grouped by the paint target whose filter stack reads them.
    pub fn changed_paint(&self, other: &StackKey) -> Option<BTreeMap<PaintTarget, BTreeSet<(u32, u32)>>> {
        if self.set != other.set
            || self.roots != other.roots
            || self.layers != other.layers
            || self.baked != other.baked
            || self.images != other.images
            || self.environment != other.environment
        {
            return None;
        }

        let size = self.set.size();
        let mut changed = BTreeMap::new();
        let previous = self.pixels.iter().map(|(key, image)| (key, image, other.pixels.get(key)));
        let added = other.pixels.iter().filter(|(key, _)| !self.pixels.contains_key(*key)).map(|(key, image)| (key, image, None));
        for (&(id, channel), Shared(image), other) in previous.chain(added) {
            let other = other.map(|shared| &shared.0);
            if other.is_some_and(|other| image.same_tiles(other)) {
                continue;
            }

            // A changed resampled instance can affect tiles outside its source grid
            if (image.width(), image.height()) != size || other.is_some_and(|other| (other.width(), other.height()) != size || image.comps() != other.comps()) {
                return None;
            }

            // Creating or removing the first stroke changes only its allocated tiles
            let target = if channel.is_some() { PaintTarget::Layer(id) } else { PaintTarget::Mask(id) };
            for tile in image.changed_tiles(other) {
                changed.entry(target).or_insert_with(BTreeSet::new).insert(tile);
            }
        }

        Some(changed)
    }
}

/// An image compared by tile identity: holding the clone keeps its tiles alive, and a tile
/// rewritten since is a different allocation (copy-on-write), so pointer equality means the
/// same pixels without reading them.
#[derive(Debug)]
struct Shared(TileImage);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        let (left_image, right_image) = (&self.0, &other.0);
        left_image.width() == right_image.width()
            && left_image.height() == right_image.height()
            && left_image.comps() == right_image.comps()
            && left_image.changed_tiles(Some(right_image)).next().is_none()
    }
}

/// Ids of a layer's mask and content effects.
fn effect_ids(l: &Layer) -> impl Iterator<Item = LayerId> + '_ {
    l.mask.iter().flat_map(|m| m.effects.iter()).chain(l.content_effects.iter()).map(|e| e.id)
}

/// A layer as far as compositing is concerned (names, color tags and folding don't matter).
fn render_view(l: &Layer) -> Layer {
    let mut l = l.clone();
    l.name.clear();
    l.color_tag = None;
    if let LayerKind::Group { collapsed, .. } = &mut l.kind {
        *collapsed = false;
    }
    l
}

impl BelowCache {
    pub(crate) fn bind_mesh(&mut self, mesh: &Arc<Mesh>) {
        if !std::ptr::eq(self.mesh.as_ptr(), mesh.as_ref()) {
            self.clear();
            self.borrowed_mesh_key = None;
            self.mesh = Arc::downgrade(mesh);
        }
    }

    pub(crate) fn bind_borrowed_mesh(&mut self, mesh: &Mesh) {
        if std::ptr::eq(self.mesh.as_ptr(), mesh) {
            return;
        }

        // A borrow alone cannot distinguish in-place edits or reuse of the same address
        let mut key = DefaultHasher::new();
        for attribute in [&mesh.positions, &mesh.normals] {
            attribute.len().hash(&mut key);
            for value in attribute {
                value.to_array().map(f32::to_bits).hash(&mut key);
            }
        }
        mesh.tangents.len().hash(&mut key);
        for value in &mesh.tangents {
            value.to_array().map(f32::to_bits).hash(&mut key);
        }
        mesh.uvs.len().hash(&mut key);
        for value in &mesh.uvs {
            value.to_array().map(f32::to_bits).hash(&mut key);
        }
        mesh.indices.hash(&mut key);
        for part in &mesh.submeshes {
            (&part.name, part.start, part.count, part.material).hash(&mut key);
        }

        let key = key.finish();
        if self.borrowed_mesh_key != Some(key) {
            self.clear();
            self.mesh = Weak::new();
            self.borrowed_mesh_key = Some(key);
        }
    }

    /// Cache the stack around `hot` from now on (a different layer empties the cache).
    pub fn set_hot(&mut self, hot: Option<LayerId>) {
        if self.hot != hot {
            self.hot = hot;
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        let tiles = std::mem::take(&mut self.tiles);

        // The bands' bytes stay counted in the ledger until they are freed
        let empty = self.ledger.empty();
        let share = std::mem::replace(&mut self.ledger, empty);

        // Native builds free cached bands off-thread to avoid a frame stall
        #[cfg(not(target_arch = "wasm32"))]
        if !tiles.is_empty() {
            let _ = std::thread::Builder::new().name("texturecraft-free".into()).spawn(move || {
                drop(tiles);
                drop(share);
            });
        }
        #[cfg(target_arch = "wasm32")]
        drop((tiles, share));

        self.order.clear();
        self.bytes = 0;
        self.key = None;
        self.held = None;
    }

    /// Empty the cache when the cache ledger evicted it for memory; a cache in use does this itself
    pub fn release_if_evicted(&mut self) {
        if self.ledger.evicted() {
            self.clear();
        }
    }

    /// A parked material can reuse its bands later. Look-ahead fields belong to the old pass.
    pub fn finish_pass(&mut self) {
        self.held = None;
        self.ahead.clear();
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether neighbourhood-filter fields are kept for the composites that follow (see [`BelowCache::ahead`]).
    pub fn holds_fields(&self) -> bool {
        self.held.is_some()
    }

    /// The byte limit: the fixed budget (for the top level and as much again for a hot layer
    /// nested in folders, whose tiles hold the stack at two or more levels), or what the cache
    /// holds plus what the cache ledger can still take, the room of caches nothing has read since
    /// this one was last used before this composite included (they are evicted as it grows).
    pub fn limit(&self) -> usize {
        match self.budget {
            Some(budget) => budget.saturating_mul(self.levels.clamp(1, 2)),
            None => self.bytes.saturating_add(self.ledger.ledger().headroom_beside(self.colder_than.unwrap_or_default())),
        }
    }

    /// Count the cache in `ledger` instead of the app's (it starts empty)
    pub fn count_in(&mut self, ledger: Arc<crate::cache_budget::CacheLedger>) {
        self.clear();
        self.ledger = LedgerShare::in_ledger(ledger);
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Bytes of an average cached tile (None while empty).
    pub fn tile_bytes(&self) -> Option<usize> {
        self.bytes.checked_div(self.tiles.len())
    }

    pub(crate) fn tile(&self, t: (u32, u32)) -> Option<&[Band]> {
        self.tiles.get(&t).map(|(_, b)| b.as_slice())
    }

    /// Mark tile `t` used now (it is evicted last).
    pub(crate) fn touch(&mut self, t: (u32, u32)) {
        let Some((stamp, _)) = self.tiles.get_mut(&t) else { return };
        self.ledger.touch();
        self.clock += 1;
        *stamp = self.clock;
        self.order.push_back((t, self.clock));

        // Drop superseded uses once they outnumber the tiles
        if self.order.len() > 2 * self.tiles.len() + 64 {
            let tiles = &self.tiles;
            self.order.retain(|(t, s)| tiles.get(t).is_some_and(|(stamp, _)| stamp == s));
        }
    }

    pub(crate) fn insert(&mut self, t: (u32, u32), mut bands: Vec<Band>) {
        self.release_if_evicted();
        for b in &mut bands {
            b.shrink_to_fit();
        }
        let size: usize = bands.iter().map(band_bytes).sum();

        // The limit counts the tiles held now: dropping some makes room within it
        let limit = self.limit();
        if size > limit {
            return;
        }

        while self.bytes + size > limit {
            let Some((old, stamp)) = self.order.pop_front() else { break };
            if self.tiles.get(&old).is_some_and(|(s, _)| *s == stamp)
                && let Some((_, d)) = self.tiles.remove(&old)
            {
                self.bytes = self.bytes.saturating_sub(d.iter().map(band_bytes).sum());
            }
        }
        self.clock += 1;
        if let Some((_, d)) = self.tiles.insert(t, (self.clock, bands)) {
            self.bytes = self.bytes.saturating_sub(d.iter().map(band_bytes).sum());
        }
        self.order.push_back((t, self.clock));
        self.bytes += size;
        self.ledger.set_bytes(self.bytes);
    }

    /// The path to the hot layer for `inp`: everything off the path is served from the cache.
    /// None when the hot layer is not drawn in the set (or drawn twice), when there is nothing
    /// to cache, or when the cached part could change (anchors read the stack, or it holds the
    /// live stroke). Empties the cache when what the cached part reads changed.
    pub(crate) fn prepare(&mut self, inp: &Inputs) -> Option<Vec<Level>> {
        self.release_if_evicted();
        if self.ledger.entry().is_some() || self.colder_than.is_none() {
            self.colder_than = Some(self.ledger.ledger().age(self.ledger.entry()));
        }
        let hot = self.hot?;
        let project = inp.project;
        let set = project.texture_set(inp.ts).ok()?;

        // Replaying cached colors would reuse the material below a lighting or validation effect
        if project
            .render_tree(&set.stack)
            .iter()
            .filter_map(|id| project.layers.get(id))
            .any(|layer| layer.reads_stack() || layer.content_effects.iter().any(|effect| effect.visible && lights_material(&effect.kind)))
        {
            if self.key.is_some() {
                self.clear();
            }

            return None;
        }

        let levels = path(project, &set.stack, hot)?;
        let off_path_roots: Vec<LayerId> = levels.iter().flat_map(|level| level.below.iter().chain(&level.above)).copied().collect();
        if off_path_roots.is_empty() && levels.len() == 1 {
            return None;
        }

        let mut cached_tree = project.render_tree(&off_path_roots);

        // Cache containing folders by state, without their children
        for level in levels.iter().take(levels.len() - 1) {
            let mut id = Some(level.at);
            for _ in 0..=MAX_DEPTH {
                let Some(instance_id) = id.filter(|instance_id| cached_tree.insert(*instance_id)) else { break };
                id = project.layers.get(&instance_id).and_then(Layer::instance_source);
            }
        }

        // Repeated hot instances cannot share the off-path cache
        if cached_tree.contains(&hot) {
            return None;
        }

        if let Some(preview) = inp.preview {
            let (PaintTarget::Layer(target) | PaintTarget::Mask(target)) = preview.target;
            if cached_tree.contains(&target)
                || cached_tree.iter().filter_map(|id| project.layers.get(id)).flat_map(effect_ids).any(|effect_id| effect_id == target)
            {
                return None;
            }
        }

        let roots = set.stack.iter().chain(levels.iter().map(|level| &level.at)).copied().collect();
        let key = StackKey::of_tree(project, inp.pixels, inp.baked, inp.images, inp.ts, roots, &cached_tree)?;
        self.levels = levels.len();
        if self.key.as_ref() != Some(&key) {
            self.clear();
            self.key = Some(key);
        }

        Some(levels)
    }
}

/// The levels from the top of `stack` down to the layer drawing `hot` (the first one
/// compositing meets), through folders and instanced folders. None when `hot` is not drawn or is
/// nested deeper than compositing goes.
fn path(p: &Project, stack: &[LayerId], hot: LayerId) -> Option<Vec<Level>> {
    let mut levels = Vec::new();
    let mut list = stack;
    for _ in 0..=MAX_DEPTH {
        let i = list.iter().position(|id| p.render_tree(&[*id]).contains(&hot))?;
        let at = *list.get(i)?;
        levels.push(Level { below: list.get(..i)?.to_vec(), at, above: list.get(i + 1..)?.to_vec() });
        let content = p.content_layer(at)?;
        if at == hot || content.id == hot || !content.is_group() {
            return Some(levels);
        }

        list = content.children();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_keeps_to_the_budget_dropping_the_least_recently_used() {
        let mut c = BelowCache { budget: Some(3 * 16), ..BelowCache::default() };
        let band = |n: usize| vec![vec![0.0; n]];
        for i in 0..5 {
            c.insert((i, 0), band(4));
        }

        assert_eq!(c.len(), 3);
        assert_eq!(c.bytes(), 48);
        assert_eq!(c.tile_bytes(), Some(16));
        assert!(c.tile((0, 0)).is_none() && c.tile((4, 0)).is_some());

        // A used tile outlives newer ones; superseded uses stay bounded
        for _ in 0..100 {
            c.touch((2, 0));
        }

        assert!(c.order.len() <= 2 * c.len() + 65);
        c.insert((5, 0), band(4));
        c.insert((6, 0), band(4));

        assert!(c.tile((2, 0)).is_some() && c.tile((3, 0)).is_none() && c.tile((4, 0)).is_none());
        assert_eq!(c.bytes(), 48);
        c.insert((9, 9), band(100));

        assert!(c.tile((9, 9)).is_none(), "bigger than the whole budget");
        c.set_hot(Some(LayerId(3)));

        assert!(c.is_empty() && c.bytes() == 0);
    }

    /// A project with one paint layer in a 128 px set, its pixels and a key builder.
    fn painted() -> (Project, PixelStore, LayerId) {
        let mut project = Project::new("t", "builtin:plane");
        project.texture_sets.push(TextureSet::new("Plane", 0, 128));
        let id = project.alloc_id();
        let layer = Layer::new(id, "Paint", LayerKind::Paint, &[Channel::BaseColor]);
        project.insert_layer(0, layer, None, false).unwrap();
        (project, PixelStore::default(), id)
    }

    fn key(project: &Project, pixels: &PixelStore) -> StackKey {
        let stack = project.texture_sets[0].stack.clone();
        StackKey::new(project, pixels, &BakedMaps::default(), &ImageStore::default(), 0, &stack).unwrap()
    }

    #[test]
    fn changed_tiles_lists_only_rewritten_tiles() {
        let (project, mut pixels, id) = painted();
        let unpainted = key(&project, &pixels);
        pixels.layer_mut(id, Channel::BaseColor, (128, 128)).set(70, 5, &[9, 9, 9, 9]);
        let before = key(&project, &pixels);
        pixels.layer_mut(id, Channel::BaseColor, (128, 128)).set(70, 6, &[1, 1, 1, 1]);
        let after = key(&project, &pixels);
        assert_eq!(unpainted.changed_tiles(&after), Some(BTreeSet::from([(1, 0)])));
        assert_eq!(after.changed_tiles(&unpainted), Some(BTreeSet::from([(1, 0)])));
        assert_eq!(before.changed_tiles(&after), Some(BTreeSet::from([(1, 0)])));
    }

    #[test]
    fn paint_on_another_set_keeps_the_first_sets_undo_tiles_local() {
        let (mut project, mut pixels, id) = painted();
        pixels.layer_mut(id, Channel::BaseColor, (128, 128)).set(70, 5, &[9; 4]);
        let first = key(&project, &pixels);
        project.texture_sets.push(TextureSet::new("Other", 1, 128));
        let other = project.alloc_id();
        project.insert_layer(1, Layer::new(other, "Paint", LayerKind::Paint, &Channel::ALL), None, false).unwrap();
        for channel in Channel::ALL {
            pixels.layer_mut(other, channel, (128, 128)).set(4, 4, &[7; 4][..channel.components() + 1]);
        }

        assert_eq!(first, key(&project, &pixels));
        pixels.layer_mut(id, Channel::BaseColor, (128, 128)).set(70, 5, &[3; 4]);
        assert_eq!(first.changed_tiles(&key(&project, &pixels)), Some(BTreeSet::from([(1, 0)])));
    }

    #[test]
    fn changed_tiles_is_none_when_a_layer_changes() {
        let (mut project, pixels, id) = painted();
        let before = key(&project, &pixels);
        project
            .layer_mut(id)
            .unwrap()
            .channels
            .insert(Channel::BaseColor, texturecraft_core::ChannelBlend { mode: texturecraft_core::BlendMode::Multiply, opacity: 0.5 });
        assert_eq!(before.changed_tiles(&key(&project, &pixels)), None);
    }

    #[test]
    fn changed_tiles_is_empty_for_identical_documents() {
        let (project, mut pixels, id) = painted();
        pixels.layer_mut(id, Channel::BaseColor, (128, 128)).set(3, 3, &[5, 5, 5, 5]);
        assert_eq!(key(&project, &pixels).changed_tiles(&key(&project, &pixels)), Some(BTreeSet::new()));
    }
}
