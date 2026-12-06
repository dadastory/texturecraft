use super::{
    Arc, BTreeMap, ImageRes, ImageStore, NO_IMAGE, TileBlending, TileGenerator, TileImageAtlas, TilePattern, TileShape, placement_work, prepare_tile_layout,
};

#[derive(Debug, Default)]
pub(crate) struct TilePatterns {
    pub(super) patterns: Vec<TilePattern>,
    pub(super) images: BTreeMap<String, Arc<ImageRes>>,
}

impl TilePatterns {
    pub(crate) fn register(&mut self, settings: TileGenerator, seed: u32) -> usize {
        if let Some(index) = self.patterns.iter().position(|p| p.seed == seed && p.settings == settings) {
            return index;
        }

        let layout = prepare_tile_layout(&settings, seed);
        let work_per_sample = placement_work(&layout);
        let index = self.patterns.len();
        self.patterns.push(TilePattern { settings, seed, layout, work_per_sample });
        index
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub(crate) fn work_per_sample(&self, index: usize) -> Option<u64> {
        self.patterns.get(index).map(|pattern| pattern.work_per_sample)
    }

    pub(crate) fn set_images(&mut self, images: &ImageStore) {
        self.images = self
            .patterns
            .iter()
            .flat_map(|pattern| {
                let settings = &pattern.settings;
                let count = if settings.shape == TileShape::Image { settings.inputs.len().min(TileGenerator::MAX_INPUTS) } else { 0 };
                settings.inputs[..count].iter().chain(settings.background_image.iter())
            })
            .filter_map(|name| images.get(name).map(|image| (name.clone(), image.clone())))
            .collect();
    }

    pub(crate) fn image_sources(&self) -> impl Iterator<Item = &Arc<ImageRes>> {
        self.images.values()
    }

    /// Append image descriptors and prepared shapes to the compositor's packed parameter buffer.
    /// All references are word offsets from its beginning, following the sRGB lookup.
    pub(crate) fn append_words(&self, words: &mut Vec<u32>, atlas: Option<&TileImageAtlas>) -> Vec<u32> {
        let mut images = BTreeMap::new();
        if let Some(atlas) = atlas {
            for (name, region) in self.images.keys().zip(&atlas.regions) {
                images.insert(name, words.len() as u32);
                words.extend([region.origin[0], region.origin[1], region.origin[2], region.size[0], region.size[1]]);
            }
        }
        let image = |name: &String| images.get(name).copied().unwrap_or(NO_IMAGE);
        self.patterns
            .iter()
            .map(|pattern| {
                let settings = &pattern.settings;
                let layout = &pattern.layout;
                let shift_offset = words.len() as u32;
                words.extend(layout.line_shifts.iter().map(|x| x.to_bits()));
                let placement_offset = words.len() as u32;
                for placement in &layout.placements {
                    let Some(tile) = placement else {
                        words.extend([0; 11]);
                        continue;
                    };

                    let input = tile.input.and_then(|index| settings.inputs.get(index)).map_or(NO_IMAGE, image);
                    let flags = tile.quarter_turns | (u32::from(tile.mirrors[0]) << 2) | (u32::from(tile.mirrors[1]) << 3);
                    words.extend([
                        tile.center.x.to_bits(),
                        tile.center.y.to_bits(),
                        tile.size.x.to_bits(),
                        tile.size.y.to_bits(),
                        tile.radius.x.to_bits(),
                        tile.radius.y.to_bits(),
                        tile.rotation[0].to_bits(),
                        tile.rotation[1].to_bits(),
                        flags,
                        input,
                        tile.luminance.to_bits(),
                    ]);
                }

                let angle = settings.shape_angle / 360.0 * std::f32::consts::TAU;
                let (sin, cos) = angle.sin_cos();
                let low = (1.0 - 2.0 * settings.position).clamp(0.0, 1.0);
                let high = (2.0 - 2.0 * settings.position).clamp(0.0, 1.0);
                let middle = (low + high) * 0.5;
                let half = (high - low) * 0.5 * (1.0 - settings.contrast);
                let shape = TileShape::ALL.iter().position(|&shape| shape == settings.shape).unwrap_or_default() as u32;
                let blending = match settings.blending {
                    TileBlending::Max => 0,
                    TileBlending::Add => 1,
                    TileBlending::AddSub => 2,
                };
                let offset = words.len() as u32;
                words.extend([
                    layout.amount[0],
                    layout.amount[1],
                    layout.reach.x.to_bits(),
                    layout.reach.y.to_bits(),
                    u32::from(settings.vertical_offset),
                    shift_offset,
                    placement_offset,
                    shape,
                    settings.shape_resolution[0],
                    settings.shape_resolution[1],
                    settings.specific.to_bits(),
                    settings.shape_tiling,
                    (settings.shape_size[0] * settings.shape_scale).to_bits(),
                    (settings.shape_size[1] * settings.shape_scale).to_bits(),
                    sin.to_bits(),
                    cos.to_bits(),
                    u32::from(settings.shape_diagonal),
                    settings.background.to_bits(),
                    settings.background_image.as_ref().map_or(NO_IMAGE, image),
                    settings.color.to_bits(),
                    blending,
                    settings.opacity.to_bits(),
                    middle.to_bits(),
                    half.to_bits(),
                    settings.global_offset[0].to_bits(),
                    settings.global_offset[1].to_bits(),
                ]);
                offset
            })
            .collect()
    }
}
