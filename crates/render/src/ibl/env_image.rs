use rayon::prelude::*;
use texturecraft_compose::environment_sky::{self, dir_of, uv_of};
use texturecraft_geom::glam::Vec3;

/// Widest imported environment kept (2K equirect: about 5.6 texels per degree).
pub const MAX_IMPORT_WIDTH: u32 = 2048;
/// Smallest imported environment: its prefiltered mip chain still ends at 4×2 texels
const MIN_IMPORT_WIDTH: u32 = 128;
const MIN_IMPORT_HEIGHT: u32 = 64;

/// An equirect HDR image (linear RGB).
#[derive(Clone, Debug)]
pub struct EnvImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<[f32; 3]>,
}

impl EnvImage {
    pub(super) fn get(&self, x: i64, y: i64) -> Vec3 {
        let xx = x.rem_euclid(self.width as i64) as u32;
        let yy = y.clamp(0, self.height as i64 - 1) as u32;
        self.data.get((yy * self.width + xx) as usize).map(|v| Vec3::from(*v)).unwrap_or(Vec3::ZERO)
    }

    /// Bilinear lookup by direction.
    pub fn sample(&self, d: Vec3) -> Vec3 {
        let uv = uv_of(d);
        let (fx, fy) = (uv.x * self.width as f32 - 0.5, uv.y * self.height as f32 - 0.5);
        let (x0, y0) = (fx.floor() as i64, fy.floor() as i64);
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let a = self.get(x0, y0).lerp(self.get(x0 + 1, y0), tx);
        let b = self.get(x0, y0 + 1).lerp(self.get(x0 + 1, y0 + 1), tx);
        a.lerp(b, ty)
    }

    /// Box-downsample by 2.
    pub fn half(&self) -> EnvImage {
        Self::half_from(self.width, self.height, |x, y| self.get(i64::from(x), i64::from(y)))
    }

    fn half_from(width: u32, height: u32, texel: impl Fn(u32, u32) -> Vec3 + Sync) -> Self {
        let (width, height, data) = environment_sky::half(width, height, texel);
        Self { width, height, data: data.into_iter().map(|rgb| rgb.to_array()).collect() }
    }

    /// An imported equirect image (`rgba` row-major, top row first, sRGB-encoded when `srgb`) as
    /// linear radiance: non-finite and negative values become 0, values are capped to the f16
    /// range, and images larger than [`MAX_IMPORT_WIDTH`] are box-downsampled. None when the
    /// pixel count does not match the size.
    pub fn from_rgba(width: u32, height: u32, rgba: &[[f32; 4]], srgb: bool) -> Option<EnvImage> {
        Self::from_pixels(width, height, rgba, srgb)
    }

    /// An equirectangular linear RGB image with the same radiance and size limits as an RGBA import.
    pub fn from_linear_rgb(width: u32, height: u32, rgb: &[[f32; 3]]) -> Option<EnvImage> {
        Self::from_pixels(width, height, rgb, false)
    }

    fn from_pixels<const COMPONENTS: usize>(width: u32, height: u32, pixels: &[[f32; COMPONENTS]], srgb: bool) -> Option<EnvImage> {
        if width == 0 || height == 0 || pixels.len() as u64 != u64::from(width) * u64::from(height) {
            return None;
        }

        let linear_rgb = |pixel: &[f32; COMPONENTS]| std::array::from_fn(|component| environment_sky::environment_linear(pixel[component], srgb));
        let mut img = if width > MAX_IMPORT_WIDTH || height > MAX_IMPORT_WIDTH {
            // Linearize only the texels that contribute to the first reduced level
            Self::half_from(width, height, |x, y| Vec3::from(linear_rgb(&pixels[y as usize * width as usize + x as usize])))
        } else {
            Self { width, height, data: pixels.par_iter().map(linear_rgb).collect() }
        };

        while img.width > MAX_IMPORT_WIDTH || img.height > MAX_IMPORT_WIDTH {
            img = img.half();
        }

        // The mip chain needs at least 4×2 texels at its last level
        if img.width < MIN_IMPORT_WIDTH || img.height < MIN_IMPORT_HEIGHT {
            let (w, h) = (img.width.max(MIN_IMPORT_WIDTH), img.height.max(MIN_IMPORT_HEIGHT));
            let data = (0..w * h).map(|i| img.sample(dir_of(((i % w) as f32 + 0.5) / w as f32, ((i / w) as f32 + 0.5) / h as f32)).to_array()).collect();
            img = EnvImage { width: w, height: h, data };
        }

        Some(img)
    }
}
