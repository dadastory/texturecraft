//! The aux views drawn on the GPU: the mesh-map, image and ID-mask views and their flat fills,
//! sampled from their source texels into a texture set's aux texture at its display size, as
//! their CPU producers ([`crate::mesh_maps::mesh_map_rgba`], `Session::image_view_rgba`,
//! `Session::id_mask_view_rgba`) do where layers composite on the CPU.

mod aux_source;
mod aux_view_gpu;
mod source_owner;

pub use aux_source::AuxSource;
pub(crate) use aux_view_gpu::AuxViewGpu;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use texturecraft_compose::BakedMaps;
    use texturecraft_core::{BakedMap, TextureSet};

    use super::AuxSource;
    use crate::headless::Headless;
    use crate::readback::Readback;

    /// The largest difference of any channel between two RGBA8 images of the same size
    fn max_difference(a: &[u8], b: &[u8]) -> u8 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    /// A map with more floats than the device's widest texture holds in rows wraps into layers
    #[test]
    fn source_texels_past_the_texture_side_wrap_into_layers() {
        let Ok(mut h) = Headless::for_tests_with_limits(|adapter| wgpu::Limits { max_texture_dimension_2d: 512, ..adapter.limits() }) else { return };
        let set = TextureSet::new("Small", 0, 512);
        let (size, scales) = (set.size(), set.block_scales());
        h.renderer.set_texture_sets(&h.device, &h.queue, &[(size, 0)], 1);
        let normal: Vec<f32> = (0..512 * 512 * 3).map(|i| ((i * 7) % 255) as f32 / 255.0).collect();
        let baked = BakedMaps { resolution: 512, maps: [(BakedMap::Normal, Arc::new(normal))].into() };

        h.renderer.draw_aux_view(&h.device, &h.queue, 0, &AuxSource::mesh_map(Some(&baked), BakedMap::Normal, &scales)).unwrap();

        let (_, _, gpu) = Readback::blocking(&h.device, &h.queue, h.renderer.aux_texture(0).unwrap()).unwrap();
        let cpu = crate::mesh_maps::mesh_map_rgba(Some(&baked), BakedMap::Normal, crate::aux_extent(size, 0), size, &scales);
        assert!(max_difference(&gpu, &cpu) <= 1, "786432 floats in 512-wide rows take 3 layers of 512 rows");
    }

    #[test]
    fn the_gpu_draws_mesh_maps_at_the_display_size_as_the_cpu_samples_them() {
        let Some(mut h) = Headless::for_required_tests() else { return };

        // Two UV tiles side by side, the second at half resolution: a wide set with block scales
        let mut set = TextureSet::new("Tiles", 0, 256);
        set.uv_tiles = vec![1001, 1002];
        set.tile_resolutions.insert(1002, 128);
        let (size, scales) = (set.size(), set.block_scales());
        h.renderer.set_texture_sets(&h.device, &h.queue, &[(size, 0)], 1);
        let occlusion: Vec<f32> = (0..128 * 256).map(|i| ((i % 256) + i / 256) as f32 / 400.0).collect();
        let normal: Vec<f32> = (0..128 * 256 * 3).map(|i| (i % 7) as f32 / 6.0 + if i % 3 == 0 { 0.4 } else { 0.0 }).collect();
        let baked = BakedMaps { resolution: 256, maps: [(BakedMap::AmbientOcclusion, Arc::new(occlusion)), (BakedMap::Normal, Arc::new(normal))].into() };
        let extent = crate::aux_extent(size, 0);

        for map in [BakedMap::AmbientOcclusion, BakedMap::Normal, BakedMap::Curvature] {
            h.renderer.draw_aux_view(&h.device, &h.queue, 0, &AuxSource::mesh_map(Some(&baked), map, &scales)).unwrap();
            let (width, height, gpu) = Readback::blocking(&h.device, &h.queue, h.renderer.aux_texture(0).unwrap()).unwrap();
            let cpu = crate::mesh_maps::mesh_map_rgba(Some(&baked), map, extent, size, &scales);

            assert_eq!((width, height), extent, "{map:?}: the set's display size, not a square");
            assert!(width > height);
            assert!(
                max_difference(&gpu, &cpu) <= 1,
                "{map:?}: GPU and CPU views differ by {} ({:?} vs {:?})",
                max_difference(&gpu, &cpu),
                &gpu[..8],
                &cpu[..8]
            );
        }
    }
}
