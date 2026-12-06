//! Image-based lighting, computed on the CPU: procedural HDR environments (no image assets),
//! a GGX-prefiltered mip chain for specular, and 9 spherical-harmonics coefficients for
//! diffuse.
//!
//! Equirect convention: `u = φ / 2π`, `v = θ / π`, direction
//! `(sin θ cos φ, cos θ, sin θ sin φ)`; row 0 is straight up.

use std::f32::consts::{PI, TAU};

use rayon::prelude::*;
use texturecraft_compose::environment_sky;
use texturecraft_geom::glam::{Vec2, Vec3};

mod env_image;

pub use env_image::{EnvImage, MAX_IMPORT_WIDTH};
pub use texturecraft_compose::environment_sky::{dir_of, radiance, sh_basis, uv_of};
pub use texturecraft_core::project::ENVIRONMENTS;

/// Narrowest and widest built-in environment rendered
const BUILT_IN_WIDTH_RANGE: std::ops::RangeInclusive<u32> = 16..=4096;

/// Render a built-in environment (unknown names give the default studio).
pub fn environment(name: &str, width: u32) -> EnvImage {
    let w = width.clamp(*BUILT_IN_WIDTH_RANGE.start(), *BUILT_IN_WIDTH_RANGE.end());
    let h = w / 2;
    let mut data = vec![[0.0f32; 3]; (w * h) as usize];
    data.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        for (x, px) in row.iter_mut().enumerate() {
            let d = dir_of((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            *px = radiance(name, d).to_array();
        }
    });
    EnvImage { width: w, height: h, data }
}

/// Most prefiltered levels made, the sharp image included
const MAX_PREFILTER_LEVELS: u32 = 8;
/// Radiance above this is clamped before prefiltering, so single bright texels do not sparkle in rough reflections
const FIREFLY_RADIANCE: f32 = 64.0;
/// Most box-filtered levels the prefilter samples from, and the narrowest one
const MAX_PYRAMID_LEVELS: usize = 10;
const MIN_PYRAMID_WIDTH: u32 = 8;
/// GGX importance samples per prefiltered texel
pub(crate) const PREFILTER_SAMPLES: u32 = 128;

fn hammersley(i: u32, n: u32) -> Vec2 {
    Vec2::new(i as f32 / n as f32, i.reverse_bits() as f32 * 2.328_306_4e-10)
}

pub(crate) fn pyramid_levels(mut width: u32) -> usize {
    let mut levels = 1;
    while levels < MAX_PYRAMID_LEVELS && width > MIN_PYRAMID_WIDTH {
        width /= 2;
        levels += 1;
    }
    levels
}

/// Box-filtered source levels shared by the CPU and GPU lighting filters.
pub(crate) fn filter_pyramid(env: &EnvImage) -> Vec<EnvImage> {
    // Clamp fireflies, then build a box pyramid to sample from (filtered importance sampling)
    let clamped = EnvImage { width: env.width, height: env.height, data: env.data.iter().map(|c| c.map(|v| v.min(FIREFLY_RADIANCE))).collect() };
    let mut pyramid = vec![clamped];
    for _ in 1..pyramid_levels(env.width) {
        if let Some(next) = pyramid.last().map(EnvImage::half) {
            pyramid.push(next);
        }
    }

    pyramid
}

/// Tangent-space half vectors and their source mip levels, in identical sample order on both routes.
pub(crate) fn filter_taps(rough: f32, size: (u32, u32), pyramid_levels: usize) -> Vec<[f32; 4]> {
    // Keep the GGX density and its inverse finite at grazing angles
    const MIN_ROUGHNESS_SQUARED: f32 = 1e-3;
    const MIN_DENSITY_DENOMINATOR: f32 = 1e-8;
    const SAMPLE_DENSITY_BIAS: f32 = 1e-6;
    let a = (rough * rough).max(MIN_ROUGHNESS_SQUARED);
    let samples = PREFILTER_SAMPLES;
    let sa_texel = 4.0 * PI / (size.0 as f32 * size.1 as f32);
    (0..samples)
        .filter_map(|i| {
            let xi = hammersley(i, samples);
            let phi = TAU * xi.x;
            let cos_t = ((1.0 - xi.y) / (1.0 + (a * a - 1.0) * xi.y)).max(0.0).sqrt();
            let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
            let ndl = 2.0 * cos_t * cos_t - 1.0;
            if ndl <= 0.0 {
                return None;
            }

            let dd = a * a / (PI * ((cos_t * cos_t) * (a * a - 1.0) + 1.0).powi(2)).max(MIN_DENSITY_DENOMINATOR);
            let sa_sample = 1.0 / (samples as f32 * dd / 4.0 + SAMPLE_DENSITY_BIAS);
            let lod = (0.5 * (sa_sample / sa_texel).log2() + 1.0).clamp(0.0, (pyramid_levels - 1) as f32);
            Some([sin_t * phi.cos(), sin_t * phi.sin(), cos_t, lod.round()])
        })
        .collect()
}

/// GGX-filtered mip chain, including the original sharp image.
pub fn prefilter(env: &EnvImage, levels: u32) -> Vec<EnvImage> {
    prefilter_owned(env.clone(), levels)
}

pub fn prefilter_owned(env: EnvImage, levels: u32) -> Vec<EnvImage> {
    let pyramid = filter_pyramid(&env);
    filter_levels(env, &pyramid, levels, || false).unwrap_or_default()
}

pub(crate) fn filter_levels(env: EnvImage, pyramid: &[EnvImage], levels: u32, cancelled: impl Fn() -> bool + Sync) -> Option<Vec<EnvImage>> {
    const MIN_WEIGHT_SUM: f32 = 1e-6;
    const POLE_ALIGNMENT: f32 = 0.999;
    let levels = levels.clamp(1, MAX_PREFILTER_LEVELS);
    let source_size = (env.width, env.height);
    let mut size = source_size;
    let mut out = vec![env];
    for l in 1..levels {
        size = ((size.0 / 2).max(4), (size.1 / 2).max(2));
        let (w, h) = size;
        let rough = l as f32 / (levels - 1) as f32;
        let table: Vec<_> = filter_taps(rough, source_size, pyramid.len())
            .into_iter()
            .map(|[x, y, z, lod]| (Vec3::new(x, y, z), 2.0 * z * z - 1.0, &pyramid[lod as usize]))
            .collect();
        let wsum: f32 = table.iter().map(|t| t.1).sum();
        let mut data = vec![[0.0f32; 3]; (w * h) as usize];
        data.par_chunks_mut(w as usize).enumerate().try_for_each(|(y, row)| {
            if cancelled() {
                return None;
            }

            for (x, px) in row.iter_mut().enumerate() {
                let n = dir_of((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let up = if n.y.abs() < POLE_ALIGNMENT { Vec3::Y } else { Vec3::X };
                let tx = up.cross(n).normalize();
                let ty = n.cross(tx);
                let mut acc = Vec3::ZERO;
                for (hv, ndl, src) in &table {
                    let hw = tx * hv.x + ty * hv.y + n * hv.z;
                    acc += src.sample(hw * (2.0 * hv.z) - n) * *ndl;
                }
                *px = (acc / wsum.max(MIN_WEIGHT_SUM)).to_array();
            }
            Some(())
        })?;

        out.push(EnvImage { width: w, height: h, data });
    }

    Some(out)
}

/// Diffuse irradiance as 9 SH coefficients, convolved with the cosine lobe and divided by π, so `Σ c·Y(n)` times albedo is the diffuse radiance
pub fn sh9(env: &EnvImage) -> [[f32; 3]; 9] {
    environment_sky::sh9_averaged(env.width, env.height, |x, y| env.get(x as i64, y as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_and_direction_round_trip() {
        for i in 1..20 {
            for j in 1..10 {
                let (u, v) = (i as f32 / 20.0, j as f32 / 10.0);
                let back = uv_of(dir_of(u, v));
                assert!((back.x - u).abs() < 1e-4 && (back.y - v).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn sh_of_a_uniform_environment_is_constant_irradiance() {
        let env = EnvImage { width: 64, height: 32, data: vec![[1.0, 1.0, 1.0]; 64 * 32] };
        let c = sh9(&env);
        for d in [Vec3::Y, Vec3::X, Vec3::NEG_Z, Vec3::new(0.3, -0.8, 0.5).normalize()] {
            let b = sh_basis(d);
            let e: f32 = (0..9).map(|k| c[k][0] * b[k]).sum();
            assert!((e - 1.0).abs() < 0.03, "{e}");
        }
    }

    #[test]
    fn prefilter_levels_shrink_and_stay_finite() {
        let env = environment("Studio Soft", 128);
        let mips = prefilter(&env, 5);
        assert_eq!(mips.len(), 5);
        assert!(mips[4].width < mips[1].width);
        for m in &mips {
            assert!(m.data.iter().all(|c| c.iter().all(|v| v.is_finite() && *v >= 0.0)));
        }
        for name in ENVIRONMENTS {
            let e = environment(name, 64);
            assert!(e.data.iter().any(|c| c[0] > 0.5), "{name} has no light");
        }
    }

    #[test]
    fn imported_images_become_safe_linear_environments() {
        assert!(EnvImage::from_rgba(4, 2, &[[0.0; 4]; 7], false).is_none(), "pixel count must match");
        // HDR values stay above 1; NaN, infinity and negatives become 0; tiny images grow to 128×64.
        let px = [[50.0, f32::NAN, -1.0, 1.0], [f32::INFINITY, 0.5, 0.25, 1.0]];
        let e = EnvImage::from_rgba(2, 1, &px, false).unwrap();
        assert_eq!((e.width, e.height), (128, 64));
        assert!(e.data.iter().all(|c| c.iter().all(|v| v.is_finite() && *v >= 0.0)));
        assert!(e.data.iter().any(|c| c[0] > 40.0), "HDR range is kept");
        // 8-bit images are sRGB-decoded; big ones are halved down to the import limit.
        let e = EnvImage::from_rgba(4096, 2048, &vec![[0.5, 0.5, 0.5, 1.0]; 4096 * 2048], true).unwrap();
        assert_eq!((e.width, e.height), (MAX_IMPORT_WIDTH, MAX_IMPORT_WIDTH / 2));
        assert!((e.data[0][0] - 0.214).abs() < 0.01, "{}", e.data[0][0]);
        let mips = prefilter(&e, 6);
        assert!(mips.iter().all(|m| m.data.iter().all(|c| c.iter().all(|v| v.is_finite()))));
    }

    /// CPU cost of a 2K import: `cargo test -p texturecraft-render --release -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_prefilter_2k() {
        let src = environment("Sunset", 2048);
        let t = std::time::Instant::now();
        let mips = prefilter(&src, 6);
        let sh = sh9(&src);
        println!("2K environment: prefilter + SH {:.0} ms ({} levels, sh0 {:?})", t.elapsed().as_secs_f64() * 1000.0, mips.len(), sh[0]);
    }
}
