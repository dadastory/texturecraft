use super::{COMPOSITE_IMAGE_WORDS, TileImage, TileWindow};

/// Per-image windows for compositing, where a linked source can have a different resolution.
pub(crate) enum CompositePaintWindow {
    Uniform(TileWindow),
    PerImage(Vec<TileWindow>),
    /// A uniform window holding one texel per display step, starting at the given offset
    Sampled {
        window: TileWindow,
        step: u32,
        offset: [u32; 2],
    },
}

/// The flag in the window's column count (`params.paint_window.z`) marking a sampled window
const SAMPLED_PAINT: u32 = 1 << 31;

impl CompositePaintWindow {
    pub fn covering(min: [u32; 2], max: [u32; 2], size: [u32; 2], images: &[TileImage]) -> Self {
        let common = TileWindow::covering(min, max, size);
        if images.iter().all(|image| [image.width(), image.height()] == size) {
            return Self::Uniform(common);
        }

        let windows = images
            .iter()
            .map(|image| {
                let source = [image.width(), image.height()];
                if source == size {
                    return common;
                }

                // Include both bilinear neighbours of each output texel, even at tile edges
                let start = std::array::from_fn(|i| (u64::from(min[i]) * u64::from(source[i]) / u64::from(size[i])) as u32);
                let end = std::array::from_fn(|i| (u64::from(max[i]) * u64::from(source[i])).div_ceil(u64::from(size[i])) as u32);
                TileWindow::covering(start.map(|p| p.saturating_sub(1)), end.map(|p| p.saturating_add(2)), source)
            })
            .collect();
        Self::PerImage(windows)
    }

    /// Keep one texel per display block when the window is uniform and `step` is above 1
    pub fn sampled(self, step: u32, offset: [u32; 2]) -> Self {
        match self {
            Self::Uniform(window) if step > 1 => Self::Sampled { window, step, offset },
            window => window,
        }
    }

    pub fn params(&self) -> [u32; 4] {
        match self {
            Self::Uniform(window) => [window.origin[0], window.origin[1], window.size[0], window.size[1]],
            Self::PerImage(_) => [u32::MAX, 0, 0, 0],
            Self::Sampled { window, .. } => [window.origin[0], window.origin[1], window.size[0] | SAMPLED_PAINT, window.size[1]],
        }
    }

    pub fn words(&self, images: &[TileImage], limit: usize) -> Option<usize> {
        let windows = match self {
            Self::Uniform(window) => return window.words(images, limit),
            Self::Sampled { window, step, offset } => return window.sampled_words(images, *step, *offset, limit),
            Self::PerImage(windows) => windows,
        };
        let mut words = images.len().max(1);
        for (&window, image) in windows.iter().zip(images) {
            words += COMPOSITE_IMAGE_WORDS;
            words = window.image_words(image, words, limit)?;
        }
        (words <= limit).then_some(words)
    }

    /// One offset per image, then the image size, tile window, tile offsets and packed pixels.
    pub fn pack(&self, images: &[TileImage], words: usize, output: &mut Vec<u32>) {
        let windows = match self {
            Self::Uniform(window) => return window.pack(images, words, output),
            Self::Sampled { window, step, offset } => return window.pack_sampled(images, *step, *offset, words, output),
            Self::PerImage(windows) => windows,
        };
        output.clear();
        output.reserve(words);
        output.resize(images.len().max(1), 0);
        for (i, (&window, image)) in windows.iter().zip(images).enumerate() {
            output[i] = output.len() as u32;
            output.extend([image.width(), image.height(), window.origin[0], window.origin[1], window.size[0], window.size[1]]);
            window.pack_image(image, output);
        }
    }
}
