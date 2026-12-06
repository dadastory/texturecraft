//! The built-in library alphas generated on the GPU (`shaders/alpha_gen.wgsl`) at the size a
//! brush needs, with their mip chain: the brush's tip texture. The CPU generators in
//! `texturecraft_paint::alphas` stay the GPU-off path and the oracle.

use texturecraft_paint::alphas::{AA, AlphaSpec, MIN_LEVEL};

/// Texels one submission of the generator draws: larger tips split into bands of rows (the tests
/// split their tips too)
const BAND_TEXELS: u32 = if cfg!(test) { 1 << 18 } else { 1 << 22 };

mod alpha_generator;
pub(crate) use alpha_generator::AlphaGenerator;

/// Mip levels of a square alpha of `side` texels: halved down to [`MIN_LEVEL`], as the CPU image
pub(crate) fn alpha_levels(side: u32) -> u32 {
    let mut levels = 1;
    while side >> levels >= MIN_LEVEL as u32 {
        levels += 1;
    }
    levels
}

fn dispatch(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bind_group: &wgpu::BindGroup, side: u32) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_library_alpha"), timestamp_writes: None });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    let groups = side.div_ceil(8);
    pass.dispatch_workgroups(groups, groups, 1);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use texturecraft_paint::alphas::{LibraryAlphaParams, library};

    use super::*;
    use crate::headless::Headless;
    use crate::readback::Readback;

    /// Every library alpha of `category` generated on the GPU at a side past the CPU image's
    /// 512 texels matches the CPU generator rendered at that side (one sample per texel), with
    /// its first mip level the mean of the finest level's 2×2 blocks
    fn family_matches_the_cpu(category: &str) {
        let Some(gpu) = Headless::for_required_tests() else { return };
        let generator = AlphaGenerator::new(&gpu.device);
        let side = 1024;
        let alphas: Vec<_> = library().iter().filter(|alpha| alpha.category == category).collect();
        assert!(!alphas.is_empty(), "{category}");
        for alpha in alphas {
            // The defaults, then every setting halfway through its range
            let halfway: LibraryAlphaParams = alpha.options().iter().map(|option| (option.control, (option.minimum + option.maximum) * 0.5)).collect();
            for params in [LibraryAlphaParams::new(), halfway] {
                let texture = generator.generate(&gpu.device, &gpu.queue, &alpha.gpu_spec(&params), side);
                let (width, height, bytes) = Readback::blocking(&gpu.device, &gpu.queue, &texture).unwrap();
                assert_eq!((width, height), (side, side));
                let on_gpu: Vec<f32> = bytemuck::pod_collect_to_vec(&bytes);
                let on_cpu = alpha.render_configured(side as usize, 1, &params);
                let differing = on_gpu.iter().zip(&on_cpu).filter(|(g, c)| (*g - *c).abs() > 0.02).count();
                assert!(differing * 200 <= on_cpu.len(), "{} {params:?}: {differing} texels differ", alpha.id);

                let (half, _, bytes) = Readback::blocking_level(&gpu.device, &gpu.queue, &texture, 1).unwrap();
                let level: Vec<f32> = bytemuck::pod_collect_to_vec(&bytes);
                let at = |x: u32, y: u32| on_gpu[(y * side + x) as usize];
                for (texel, value) in level.iter().enumerate() {
                    let (x, y) = (texel as u32 % half, texel as u32 / half);
                    let mean = (at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1)) * 0.25;
                    assert!((value - mean).abs() < 1e-5, "{}: mip", alpha.id);
                }
            }
        }
    }

    #[test]
    fn basic_alphas_generate_on_the_gpu_as_on_the_cpu() {
        family_matches_the_cpu("Basic");
    }

    #[test]
    fn grunge_alphas_generate_on_the_gpu_as_on_the_cpu() {
        family_matches_the_cpu("Grunge");
    }

    #[test]
    fn organic_alphas_generate_on_the_gpu_as_on_the_cpu() {
        family_matches_the_cpu("Organic");
    }

    #[test]
    fn hard_surface_alphas_generate_on_the_gpu_as_on_the_cpu() {
        family_matches_the_cpu("Hard surface");
    }

    #[test]
    fn stencil_letters_generate_on_the_gpu_as_on_the_cpu() {
        family_matches_the_cpu("Stencil letters");
    }
}
