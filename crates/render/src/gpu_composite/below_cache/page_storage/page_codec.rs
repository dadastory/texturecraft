use std::sync::{Arc, Mutex, mpsc};

use bytemuck::Zeroable;

use crate::cached_pipelines::CachedPipelines as _;
use crate::gpu_composite::MaterialCacheAccounting;

use super::{
    MATERIAL_CACHE_PAGE, PageLayout, PageParams, PendingPackedSize, RANGE_GROUPS, RestoreRegion, StoredPage, WORKGROUP, binding, dispatch, encoder, page_count,
    page_size, plane_formats, raw_view,
};

pub(in super::super::super) struct PageCodec {
    classify: wgpu::ComputePipeline,
    pub(super) layout: wgpu::ComputePipeline,
    pack: wgpu::ComputePipeline,
    pub(super) restore: wgpu::ComputePipeline,
}

impl PageCodec {
    pub(in super::super::super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_material_cache_storage"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../../shaders/material_cache_storage.wgsl").into()),
        });
        let pipeline = |entry_point| {
            device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: None,
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self { classify: pipeline("classify_page"), layout: pipeline("layout_pages"), pack: pipeline("pack_page"), restore: pipeline("restore_page") }
    }

    /// The capacity required if all enabled component planes vary at 16 bits. Formats and
    /// offsets are chosen on the device. Constant planes receive header words only within
    /// this reservation; absent channels have no planes at all.
    pub(in super::super::super) fn packed_capacity(size: [u32; 2], planes: u32) -> u64 {
        let pages = page_count(size);
        let columns = size[0].div_ceil(MATERIAL_CACHE_PAGE);
        (0..pages)
            .map(|page| {
                let [width, height] = page_size(page, columns, size);
                u64::from(2 + (width * height).div_ceil(2)) * u64::from(planes) * 4
            })
            .sum()
    }

    /// Encode, lay out and pack the material on the queue that produced it. A later
    /// foreground draw on the same queue can use the result immediately after submission.
    pub(in super::super::super) fn store(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        raw: &wgpu::Texture,
        size: [u32; 2],
        channels: u32,
        accounting: &Arc<MaterialCacheAccounting>,
    ) -> Result<(Vec<StoredPage>, PendingPackedSize), String> {
        let (planes, allow_8_bits) = plane_formats(channels);
        if planes == 0 || raw.width() != size[0] || raw.height() != size[1] || raw.depth_or_array_layers() != planes {
            return Err("The GPU material cache batch does not match the requested layout.".into());
        }

        let pages = page_count(size);
        let (packed, readback) = crate::gpu_trace::scoped(device, "packing GPU material cache pages", || {
            let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
            let storage = wgpu::BufferUsages::STORAGE;
            let from_gpu = storage | wgpu::BufferUsages::COPY_SRC;
            let stats = buffer("tc_material_page_bounds", u64::from(pages) * u64::from(planes) * u64::from(RANGE_GROUPS) * 8, storage);
            let cursor = buffer("tc_material_page_offset", 4, from_gpu);
            let readback = buffer("tc_material_cache_used_bytes", 4, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
            let packed = buffer("tc_material_cache_batch", Self::packed_capacity(size, planes), from_gpu);
            let mut params = PageParams::for_batch(size);
            params.rect = [allow_8_bits[0], allow_8_bits[1], 2 * pages * planes, 0];
            let params = params.upload(device)?;
            let raw_view = raw_view(raw);
            let raw_binding = || binding(1, wgpu::BindingResource::TextureView(&raw_view));
            let params_binding = || binding(0, params.as_entire_binding());
            let stats_binding = || binding(2, stats.as_entire_binding());
            let packed_binding = || binding(3, packed.as_entire_binding());
            let group = |pipeline: &wgpu::ComputePipeline, entries: &[wgpu::BindGroupEntry<'_>]| {
                device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipeline.get_bind_group_layout(0), entries })
            };
            let classify = group(&self.classify, &[params_binding(), raw_binding(), stats_binding()]);
            let layout = group(&self.layout, &[params_binding(), stats_binding(), packed_binding(), binding(6, cursor.as_entire_binding())]);
            let pack = group(&self.pack, &[params_binding(), raw_binding(), packed_binding()]);
            let mut encoder = encoder(device);
            dispatch(&mut encoder, &self.classify, &classify, [RANGE_GROUPS, planes, pages]);
            dispatch(&mut encoder, &self.layout, &layout, [pages.div_ceil(WORKGROUP), planes, 1]);
            let area = size.map(|side| side.min(MATERIAL_CACHE_PAGE)).into_iter().product::<u32>();
            dispatch(&mut encoder, &self.pack, &pack, [area.div_ceil(2 * WORKGROUP), planes, pages]);
            encoder.copy_buffer_to_buffer(&cursor, 0, &readback, 0, 4);
            queue.submit([encoder.finish()]);
            Ok::<_, String>((packed, readback))
        })??;

        let (send, mapped) = mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(send.send(result)));
        let charge = super::super::CacheBufferCharge::new(accounting, packed.size());
        let submission_charge = charge.clone();
        accounting.release_on_completion(queue, submission_charge);

        let pending = PendingPackedSize {
            charge,
            packed_bytes: None,
            allocation: packed.clone(),
            header_bytes: u64::from(pages * planes) * 8,
            readback,
            mapped: Mutex::new(mapped),
        };
        let columns = size[0].div_ceil(MATERIAL_CACHE_PAGE);
        let stored = (0..pages)
            .map(|page| StoredPage { packed: packed.clone(), layout: PageLayout { size: page_size(page, columns, size), header: page * planes * 2 }, planes })
            .collect();
        Ok((stored, pending))
    }

    pub(in super::super::super) fn restore(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        page: &StoredPage,
        scratch: &wgpu::Buffer,
        target: RestoreRegion,
    ) -> Result<(), String> {
        let [width, height] = page.layout.size;
        let mut params = PageParams { page: [width, height, page.layout.header, page.planes * 2], ..PageParams::zeroed() };
        params.rect = [target.origin[0], target.origin[1], target.size[0], target.size[1]];
        params.scratch = [target.word, target.pitch, target.plane_words, 0];
        let params = params.upload(device)?;
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_restore_material_page"),
            layout: &self.restore.get_bind_group_layout(0),
            entries: &[binding(0, params.as_entire_binding()), binding(4, page.packed.as_entire_binding()), binding(5, scratch.as_entire_binding())],
        });
        dispatch(encoder, &self.restore, &group, [target.size[0].div_ceil(8), target.size[1].div_ceil(8), page.planes]);
        Ok(())
    }
}
