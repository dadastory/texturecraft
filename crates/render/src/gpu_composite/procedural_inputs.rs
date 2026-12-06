use super::{
    AnchorInputs, BTreeSet, CurvatureDetail, CurvatureMode, ENVIRONMENT_WORDS, Filter, ImageUse, LOOKUP_WORDS, MaterialImages, NEIGHBOURHOOD_OPCODE,
    NeighbourhoodFilter, Operation, Zeroable,
};
use super::{BTreeMap, generator_p2, gpu_curvature, p3b};
use texturecraft_core::{TileGrid, UDIM_RANGE};

/// A UV tile without its image in a tile-image table (`TILE_IMAGE_ABSENT` in composite.wgsl)
pub(crate) const TILE_IMAGE_ABSENT: u32 = 0xffff_fffe;

pub(super) struct ProceduralInputs {
    /// Texels per side of a UV tile at the base stage's scale (the set's resolution, or a UV
    /// tile atlas's block)
    pub(super) resolution: u32,
    /// The set's own resolution, the texture set size of `OutputResolution::output_size`
    pub(super) texture_set: u32,
    /// The working atlas's longest side, which caps filter radii
    pub(super) longest_side: u32,
    /// P8: a UV tile atlas's block side, where a whole-tile stage finds its tile
    pub(super) block: u32,
    /// P8: the tile resolutions of a UV tile atlas's further scales (`udim::UdimLayout::levels`),
    /// each a neighbourhood stage of its own after the base stage
    pub(super) levels: Vec<u32>,
    /// P8: each generator stage's (filter, cell) at those further scales, by generator stage
    pub(super) generator_levels: Vec<Vec<(Option<NeighbourhoodFilter>, u32)>>,
    /// P1: the second stage of a generator stage (by index), its blur at each UV tile scale: the
    /// global blur after a section adjusted between the two
    pub(super) generator_second_stages: BTreeMap<usize, Vec<Option<NeighbourhoodFilter>>>,
    pub(super) ramp_words: Vec<u32>,
    pub(super) curvature_sizes: [bool; gpu_curvature::SIZES],
    pub(super) filters: Vec<(Filter, f32)>,
    pub(super) materials: MaterialImages,
    pub(super) generator_stages: Vec<(Option<NeighbourhoodFilter>, u32)>,
    pub(super) generator_sources: Vec<Operation>,
    pub(super) anchors: AnchorInputs,
    /// A neighbourhood stage a package lowering asked to run right before the effect's own
    /// operation ([`Self::precede_with_stage`]); the callers of `point_effect` push it first.
    pub(super) preceding_stage: Option<Operation>,
    /// Source operations effects read as image inputs (`register_input`), appended after the
    /// effects like the generators' sources.
    pub(super) input_sources: Vec<Operation>,
    /// Side-table words that hold an image's record offset once the atlas is laid out
    /// (`pack_image`): (word index in the side table, image index).
    pub(super) image_words: Vec<(u32, u32)>,
    /// The side-table word where the environment's diffuse light starts, filled at upload
    /// (`reserve_environment`).
    pub(super) environment_word: Option<u32>,
    /// A lowering reads the Height and World Normal bake rows (`read_bake_rows`).
    pub(super) bake_rows: bool,
    /// The image inputs (`register_input` references) read as colour (`register_color_input`).
    pub(super) color_inputs: BTreeSet<u32>,
    /// P3b: the whole-map generator fields, one array layer each (`p3b::operation`)
    pub(super) p3b_fields: Vec<p3b::field_request::FieldRequest>,
    /// P2: the generators' micro details
    pub(super) micro: generator_p2::MicroPlan,
    /// P8: the UV tile atlas's grid of blocks (None for a classic set), where a fill with one
    /// image per UV tile finds each block's image (`pack_tile_images`)
    pub(super) tile_grid: Option<TileGrid>,
    /// The tile-image tables packed so far (`pack_tile_images`): their tiles, how their images
    /// are read, and their offset
    pub(super) tile_tables: Vec<(BTreeMap<u32, String>, ImageUse, u32)>,
}

impl ProceduralInputs {
    pub(super) fn new(resolution: u32) -> Self {
        Self {
            resolution,
            texture_set: resolution,
            longest_side: resolution,
            block: resolution,
            levels: Vec::new(),
            generator_levels: Vec::new(),
            generator_second_stages: BTreeMap::new(),
            ramp_words: Vec::new(),
            curvature_sizes: [false; gpu_curvature::SIZES],
            filters: Vec::new(),
            materials: MaterialImages::default(),
            generator_stages: Vec::new(),
            generator_sources: Vec::new(),
            anchors: AnchorInputs::default(),
            preceding_stage: None,
            input_sources: Vec::new(),
            image_words: Vec::new(),
            environment_word: None,
            bake_rows: false,
            color_inputs: BTreeSet::new(),
            p3b_fields: Vec::new(),
            micro: generator_p2::MicroPlan::default(),
            tile_grid: None,
            tile_tables: Vec::new(),
        }
    }

    /// The side-table table of one image per UV tile, read by `uv_tile_image` in WGSL: the
    /// grid's columns and rows, then each atlas block's image record row by row (filled when the
    /// atlas is laid out, `u32::MAX` while the image is missing), [`TILE_IMAGE_ABSENT`] where the
    /// block's UV tile has no image: a fill covers nothing there. A classic set is the one tile
    /// 1001, else the first image, as the CPU's `Texel::tile_image` reads it. The same tiles read
    /// the same way share one table. None when the side table is full.
    pub(super) fn pack_tile_images(&mut self, tiles: &BTreeMap<u32, String>, usage: ImageUse) -> Option<u32> {
        if let Some(&(_, _, table)) = self.tile_tables.iter().find(|(packed, packed_usage, _)| packed == tiles && *packed_usage == usage) {
            return Some(table);
        }

        let image = |udim: u32| tiles.get(&udim).filter(|name| !name.is_empty());
        let (grid, names): ((u32, u32), Vec<Option<&String>>) = match self.tile_grid {
            Some(grid) => ((grid.cols, grid.rows), (0..grid.rows).flat_map(|row| (0..grid.cols).map(move |column| image(grid.udim(column, row)))).collect()),
            None => ((1, 1), vec![tiles.get(UDIM_RANGE.start()).or_else(|| tiles.values().next()).filter(|name| !name.is_empty())]),
        };
        let table = self.pack_words(&[grid.0, grid.1])?;
        for name in names {
            match name {
                Some(name) => self.pack_image(name, usage)?,
                None => self.pack_words(&[TILE_IMAGE_ABSENT])?,
            };
        }
        self.tile_tables.push((tiles.clone(), usage, table));
        Some(table)
    }

    /// [`Self::register_input`] for an input read as colour: a neighbourhood stage's field then
    /// carries its RGB in words 5..8 (`input_color_at` in neighbourhood.wgsl), and a point
    /// operation reads it with `effect_input_color(effect, texel)`. P5: Color Match's inputs.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn register_color_input(&mut self, source: Operation) -> u32 {
        let reference = self.register_input(source);
        self.color_inputs.insert(reference);
        reference
    }

    /// Reserve the [`ENVIRONMENT_WORDS`] side-table words that hold the viewport environment's
    /// diffuse light (`EnvironmentSh`): its nine RGB coefficients as f32 bits in `sh_basis` order
    /// (coefficient `i`, component `k` at word `3 i + k`), then the environment rotation in
    /// radians. The program keeps the project's display settings from compile and fills the words
    /// when it learns the images (`CompositeProgram::set_tile_images`), so a turned or changed
    /// environment needs no other lowering. Returns their absolute offset (like `pack_words`); a
    /// second reservation returns the same words. P6: Baked Lighting Environment.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn reserve_environment(&mut self) -> Option<u32> {
        if let Some(word) = self.environment_word {
            return LOOKUP_WORDS.checked_add(word);
        }

        let word = u32::try_from(self.ramp_words.len()).ok()?;
        let offset = self.pack_words(&[0; ENVIRONMENT_WORDS])?;
        self.environment_word = Some(word);
        Some(offset)
    }

    /// Ask for the bake rows after the built-in maps: the baked Height and World Normal at
    /// `baked_block_at(pixel, 1u)` in WGSL (x the height, yzw the stored world normal, f32 bits),
    /// present when `bake_has(BAKED_HEIGHT)` / `bake_has(BAKED_WORLD_NORMAL)`. The rows exist only
    /// in programs that ask and only for the maps that are baked. P6: lighting's height slope and
    /// detail normal.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn read_bake_rows(&mut self) {
        self.bake_rows = true;
    }

    /// Register `source` (a `source_operation`) as an effect's image input: the returned
    /// reference goes in the effect operation's `effects[3]`. The program appends the source
    /// after the effects and rebinds the reference to its operation index plus one, which a
    /// neighbourhood stage then evaluates into its field's sixth word (`FilterStage::input`) and
    /// a point operation reads with `effect_input(effect, texel)` in WGSL. The CPU reads inputs
    /// with `Sampling::default()` (Bilinear HQ): build the source with P1's sampling.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn register_input(&mut self, source: Operation) -> u32 {
        self.input_sources.push(source);
        self.input_sources.len() as u32
    }

    /// A side-table word that will hold image `name`'s record offset (the atlas layout of
    /// `MaterialImages`, `u32::MAX` while the image is missing): the returned offset goes where
    /// the operation's shader reads it with `param_word`, and `image_texel_nearest` reads the
    /// image there (P3: a Color Selection's ID map).
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn pack_image(&mut self, name: &str, usage: ImageUse) -> Option<u32> {
        let image = self.materials.register_image(name, usage);
        let word = u32::try_from(self.ramp_words.len()).ok()?;
        let offset = self.pack_words(&[u32::MAX])?;
        self.image_words.push((word, image));
        Some(offset)
    }

    /// Lets a package lowering (in `packages::lower_filter`) run the neighbourhood stage of
    /// `filter` right before the effect's own operation: one effect, two operations. This is the
    /// seam of the Gradient's `input.blur` (P4 defines the stage, P2 the gradient that follows).
    /// The point operation then reads the stage's output field in place of the content, so a
    /// stage that must keep the original colour (for the opacity mix) passes its derived value in
    /// a component or the sixth field word, as P4 defines it. None, and nothing queued, when the
    /// GPU has no stage for `filter` or its size reaches nothing.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn precede_with_stage(&mut self, filter: &Filter, opacity: f32) -> Option<()> {
        NeighbourhoodFilter::new(filter, self.resolution, self.longest_side, opacity, None)?;
        let ids = [0, NEIGHBOURHOOD_OPCODE, u32::try_from(self.filters.len()).ok()?, 0];
        self.filters.push((filter.clone(), opacity));
        self.preceding_stage = Some(Operation { ids, low: [0.0, 0.0, 0.0, opacity.clamp(0.0, 1.0)], ..Operation::zeroed() });
        Some(())
    }

    pub(super) fn pack_rgb(&mut self, colors: &[[f32; 3]]) -> Option<[u32; 2]> {
        if colors.iter().flatten().any(|value| !value.is_finite()) {
            return None;
        }

        let offset = LOOKUP_WORDS.checked_add(u32::try_from(self.ramp_words.len()).ok()?)?;
        let count = u32::try_from(colors.len()).ok()?;
        self.ramp_words.extend(colors.iter().flatten().map(|value| value.to_bits()));
        Some([offset, count])
    }

    /// Append finite `values` to the parameter side table (the words after the sRGB lookup in
    /// binding 2, shared with [`Self::pack_rgb`]) and return their absolute word offset for
    /// `Operation::ext[0]`. The shader reads them with `param(op, i)`. None for a non-finite value.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn pack_params(&mut self, values: &[f32]) -> Option<u32> {
        if values.iter().any(|value| !value.is_finite()) {
            return None;
        }

        let words: Vec<u32> = values.iter().map(|value| value.to_bits()).collect();
        self.pack_words(&words)
    }

    /// [`Self::pack_params`] for raw words (counts, packed flags, offsets); read with `param_word(op, i)`.
    #[allow(dead_code)] // Used by the GPU port packages
    pub(super) fn pack_words(&mut self, words: &[u32]) -> Option<u32> {
        let offset = LOOKUP_WORDS.checked_add(u32::try_from(self.ramp_words.len()).ok()?)?;
        self.ramp_words.extend_from_slice(words);
        Some(offset)
    }

    pub(super) fn pack_curvature(&mut self, detail: &CurvatureDetail, derive_levels: bool) -> Option<[f32; 2]> {
        let offset = LOOKUP_WORDS.checked_add(u32::try_from(self.ramp_words.len()).ok()?)?;
        if offset >= 1 << 24 || detail.weights.iter().any(|weight| !weight.is_finite()) {
            return None;
        }

        self.ramp_words.extend(detail.weights.map(|weight| weight.clamp(0.0, 1.0).to_bits()));
        for (size, needed) in self.curvature_sizes.iter_mut().zip(detail.blurred_sizes_in_use()) {
            *size |= derive_levels && needed;
        }
        let mode = match detail.mode {
            CurvatureMode::Edges => 1.0,
            CurvatureMode::Cavities => 2.0,
            CurvatureMode::Both => 3.0,
            CurvatureMode::Raw => 4.0,
        };
        Some([offset as f32, mode])
    }
}
