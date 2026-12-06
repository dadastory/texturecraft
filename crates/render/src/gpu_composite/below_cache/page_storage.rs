use bytemuck::{Pod, Zeroable};
use texturecraft_core::Channel;

use super::super::channel_slot;
use super::super::gpu_compositor::upload_composite_buffer;
use super::MATERIAL_CACHE_PAGE;

const RANGE_GROUPS: u32 = 4;
const WORKGROUP: u32 = 64;

mod page_codec;
pub(in super::super) use page_codec::PageCodec;

mod page_layout;
use page_layout::PageLayout;

mod page_params;
use page_params::PageParams;

mod pending_packed_size;
pub(in super::super) use pending_packed_size::PendingPackedSize;

mod restore_region;
pub(in super::super) use restore_region::RestoreRegion;

mod stored_page;
pub(in super::super) use stored_page::StoredPage;

fn page_count(size: [u32; 2]) -> u32 {
    size.into_iter().map(|side| side.div_ceil(MATERIAL_CACHE_PAGE)).product()
}

fn page_size(page: u32, columns: u32, size: [u32; 2]) -> [u32; 2] {
    let origin = [page % columns, page / columns].map(|index| index * MATERIAL_CACHE_PAGE);
    std::array::from_fn(|axis| (size[axis] - origin[axis]).min(MATERIAL_CACHE_PAGE))
}

fn plane_formats(channels: u32) -> (u32, [u32; 2]) {
    let mut selected: Vec<_> = Channel::ALL.into_iter().take(Channel::SHADED_COUNT).filter(|&channel| channels & (1 << channel_slot(channel)) != 0).collect();
    selected.sort_unstable_by_key(|&channel| channel_slot(channel));
    let mut planes = 0;
    let mut allow_8_bits = [0; 2];
    for channel in selected {
        if matches!(channel, Channel::Roughness | Channel::Metallic) {
            allow_8_bits[planes / 32] |= 1 << (planes % 32);
        }
        planes += channel.components();
    }
    (planes as u32, allow_8_bits)
}

fn raw_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

fn binding(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

fn encoder(device: &wgpu::Device) -> wgpu::CommandEncoder {
    device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_material_cache_storage") })
}

fn dispatch(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, group: &wgpu::BindGroup, [x, y, z]: [u32; 3]) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(x, y, z);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::mpsc;

    use super::super::{BelowCache, CompositeRegion, MaterialCacheJob};
    use super::*;
    use crate::headless::Headless;

    #[test]
    fn material_batch_compacts_pages_independently_and_restores_subregions() {
        let Some(gpu) = Headless::for_required_tests() else { return };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let size = [MATERIAL_CACHE_PAGE + 9, MATERIAL_CACHE_PAGE + 7];
        let area = size[0] * size[1];
        let planes = 7;
        let channels = [Channel::BaseColor, Channel::AmbientOcclusion, Channel::Roughness, Channel::Metallic, Channel::Height]
            .into_iter()
            .map(|channel| 1 << channel_slot(channel))
            .fold(0, |mask, bit| mask | bit);
        let fixture = |plane, texel| {
            let t = texel as f32 / (area - 1) as f32;
            let page_x = texel % size[0] / MATERIAL_CACHE_PAGE;
            let page_y = texel / size[0] / MATERIAL_CACHE_PAGE;
            match plane {
                0 => 0.321234 + 0.125 * (page_x + 2 * page_y) as f32,
                1 => t,
                2 => 0.0,
                3 => -80000.0 + 240000.0 * t,
                4 => t * 0.8,
                5 => 1.0 - t,
                _ => 0.7 - 1.5 * t,
            }
        };
        let raw = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tc_material_cache_raw_fixture"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: planes },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels: Vec<u32> = (0..planes).flat_map(|plane| (0..area).map(move |texel| fixture(plane, texel).to_bits())).collect();
        queue.write_texture(
            raw.as_image_copy(),
            bytemuck::cast_slice(&pixels),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: Some(size[1]) },
            raw.size(),
        );
        let codec = PageCodec::new(device);
        let (pages, allocation) = codec.store(device, queue, &raw, size, channels, &Default::default()).unwrap();

        assert_eq!(pages.len(), 4);
        assert!(pages.iter().all(|page| page.allocation() == pages[0].allocation()));

        let [x, y] = [1, 2];
        let [width, height] = [3, 2];
        let (base, pitch, plane_words) = (2, 5, 15);
        let segment = planes * plane_words;
        let scratch_bytes = u64::from(base + pages.len() as u32 * segment) * 4;
        let header_bytes = (pages.len() as u64) * u64::from(planes) * 8;
        let buffer = |size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let scratch = buffer(scratch_bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let staging = buffer(scratch_bytes + header_bytes, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let mut encoder = encoder(device);
        for (index, page) in pages.iter().enumerate() {
            let target = RestoreRegion { origin: [x, y], size: [width, height], word: base + index as u32 * segment, pitch, plane_words };
            codec.restore(device, &mut encoder, page, &scratch, target).unwrap();
        }
        encoder.copy_buffer_to_buffer(&scratch, 0, &staging, 0, scratch_bytes);
        encoder.copy_buffer_to_buffer(pages[0].allocation(), 0, &staging, scratch_bytes, header_bytes);
        queue.submit([encoder.finish()]);
        let (send, received) = mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(send.send(result)));
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).unwrap();
        received.recv().unwrap().unwrap();
        let data = staging.slice(..).get_mapped_range().unwrap();
        let (pixels, headers) = data.split_at(scratch_bytes as usize);
        let pixels: &[f32] = bytemuck::cast_slice(pixels);
        let headers: &[[u32; 2]] = bytemuck::cast_slice(headers);

        // Shader encodings for constant, unsigned 8/16-bit, signed 16-bit and bfloat16
        let encodings = [0, 2, 0, 5, 1, 1, 3];
        let mut payload = Vec::new();
        for (page, headers) in pages.iter().zip(headers.chunks_exact(planes as usize)) {
            let [width, height] = page.layout.size;
            for (&[encoding, offset], expected) in headers.iter().zip(encodings) {
                assert_eq!(encoding, expected);
                if encoding != 0 {
                    let words = (width * height).div_ceil(if encoding == 1 { 4 } else { 2 });
                    payload.push((offset, words));
                }
            }
        }
        payload.sort_unstable();
        let mut next = (header_bytes / 4) as u32;
        for (offset, words) in payload {
            assert_eq!(offset, next, "the GPU packs varying planes without gaps or overlap");
            next += words;
        }

        assert!(u64::from(next) * 4 < pages[0].allocation().size(), "constant and 8-bit planes occupy fewer words than the reservation");
        let tolerances = [0.0, 1.0 / 65535.0, 0.0, 512.0, 0.5 / 255.0 + f32::EPSILON, 0.5 / 255.0 + f32::EPSILON, 1.0 / 32767.0];
        for page in 0..4 {
            let [left, top] = [page % 2, page / 2].map(|index| index * MATERIAL_CACHE_PAGE);
            for plane in 0..planes {
                for row in 0..height {
                    for col in 0..width {
                        let expected = fixture(plane, (top + y + row) * size[0] + left + x + col);
                        let actual = pixels[(base + page * segment + plane * plane_words + row * pitch + col) as usize];
                        assert!((actual - expected).abs() <= tolerances[plane as usize], "page {page}, plane {plane}: got {actual}, expected {expected}");
                    }
                }
            }
        }
        let mut cache = BelowCache::default();
        let region = CompositeRegion::from_pixels([0, 0], size);
        cache.insert(region, (pages, allocation), MaterialCacheJob::new(region)).unwrap();
        cache.reclaim_unused_capacity(device, queue, u64::MAX);

        assert_eq!(cache.stored_bytes(), u64::from(next) * 4, "idle reclamation keeps only the bytes the GPU wrote");
    }
}
