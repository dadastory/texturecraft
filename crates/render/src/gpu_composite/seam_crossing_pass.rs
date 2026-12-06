use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use super::exact_sources::ExactSources;
use super::gpu_compositor::upload_composite_buffer;
use super::resident_crossings::{CrossedList, ResidentCrossings, VALUE_BYTES};
use super::seam_update::SeamUpdate;
use super::source_texels::SourceTexels;
use super::{CompositeRegion, SeamCrossings, SeamMap};
use crate::cached_pipelines::CachedPipelines as _;
use crate::mips_dirty::MipsDirty;

/// Invocations of one `gather` workgroup (`seam_crossing.wgsl`)
const GATHER_GROUP: u32 = 64;

/// Copies each padding texel past a UV seam from its source after the composite: a compute pass
/// reads the sources, then points drawn on the padding texels write the components that cross
pub(crate) struct SeamCrossingPass {
    module: wgpu::ShaderModule,
    gather: wgpu::ComputePipeline,
    /// The Orm map's gather with the unmultiplied occlusion channel, made the first time a set needs it
    gather_occlusion: Option<wgpu::ComputePipeline>,
    /// The same two gathers from a reduced display's sources, made the first time one needs them
    gather_exact: [Option<wgpu::ComputePipeline>; 2],
    /// Copies the composited sources' words out of a band, made the first time a reduced display needs it
    source_gather: Option<wgpu::ComputePipeline>,
    /// One per target format, written components and whether it multiplies in the padding texel's bake
    scatter: Vec<((wgpu::TextureFormat, wgpu::ColorWrites, bool), wgpu::RenderPipeline)>,
    /// Each texture set's padding map on the device, kept while the set's other inputs stay cached
    resident: BTreeMap<usize, ResidentCrossings>,
    /// Each texture set's gathered words of a reduced display's sources, one slot per source, reused by its updates
    words: BTreeMap<usize, wgpu::Buffer>,
    /// The padding map whose pairs the device cannot hold, with why, so an update does not build them again
    refused: Option<(Weak<CrossedList>, u32, String)>,
}

impl SeamCrossingPass {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_seam_crossing"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../shaders/seam_crossing/crossing.wgsl"),
                    include_str!("../shaders/seam_crossing/exact.wgsl"),
                    include_str!("../shaders/seam_crossing/placed.wgsl"),
                    include_str!("../shaders/seam_crossing.wgsl")
                )
                .into(),
            ),
        });
        let gather = gather_pipeline(device, &module, "gather");
        Self {
            module,
            gather,
            gather_occlusion: None,
            gather_exact: [None, None],
            source_gather: None,
            scatter: Vec::new(),
            resident: BTreeMap::new(),
            words: BTreeMap::new(),
            refused: None,
        }
    }

    /// Free the uploaded lists
    pub(super) fn release(&mut self) {
        self.resident.clear();
        self.words.clear();
        self.refused = None;
    }

    /// Free texture set `ts`'s uploaded list and source words, reporting whether either was held.
    pub(super) fn release_set(&mut self, ts: usize) -> bool {
        let removed_list = self.resident.remove(&ts).is_some();
        let removed_words = self.words.remove(&ts).is_some();
        removed_list || removed_words
    }

    /// Free the lists of the texture sets from `count` on
    pub(super) fn retain_sets(&mut self, count: usize) {
        self.resident.retain(|&ts, _| ts < count);
        self.words.retain(|&ts, _| ts < count);
    }

    /// Free the lists whose padding map is gone
    pub(super) fn release_unused(&mut self) {
        self.resident.retain(|_, resident| !resident.orphaned());
        self.words.retain(|ts, _| self.resident.contains_key(ts));
        if self.refused.as_ref().is_some_and(|(list, _, _)| list.strong_count() == 0) {
            self.refused = None;
        }
    }

    /// Bytes texture set `ts`'s list holds on the device
    pub(super) fn bytes(&self, ts: usize) -> u64 {
        self.resident.get(&ts).map_or(0, ResidentCrossings::bytes) + self.words.get(&ts).map_or(0, wgpu::Buffer::size)
    }

    /// Bytes uploading `crossings` for texture set `ts` at a display halved `shift` times would add,
    /// none when it is on the device or refused
    pub(super) fn missing_bytes(&self, ts: usize, shift: u32, crossings: &SeamCrossings) -> u64 {
        let known = self.resident.get(&ts).is_some_and(|resident| resident.holds(&crossings.pairs, shift)) || self.refused_reason(crossings, shift).is_some();
        if known {
            return 0;
        }

        // The set's earlier list is replaced, not added to (its source words stay, `missing_words` counts them)
        // Only the pairs the display shows are uploaded
        let pairs = u64::try_from(crossings.shown_count(shift)).unwrap_or(u64::MAX);
        ResidentCrossings::bytes_for(pairs, shift).saturating_sub(self.resident.get(&ts).map_or(0, ResidentCrossings::bytes))
    }

    fn refused_reason(&self, crossings: &SeamCrossings, shift: u32) -> Option<&str> {
        let list = Arc::downgrade(&crossings.pairs);
        self.refused.as_ref().filter(|(refused, at, _)| *at == shift && refused.ptr_eq(&list)).map(|(_, _, reason)| reason.as_str())
    }

    /// Texture set `ts`'s list on the device, uploaded when it holds another padding map or none
    pub(super) fn resident_for(&mut self, device: &wgpu::Device, ts: usize, shift: u32, crossings: &SeamCrossings) -> Result<&ResidentCrossings, String> {
        if !self.resident.get(&ts).is_some_and(|resident| resident.holds(&crossings.pairs, shift)) {
            if let Some(reason) = self.refused_reason(crossings, shift) {
                return Err(reason.to_owned());
            }

            // The set's earlier padding map is not shown any more
            self.resident.remove(&ts);
            let limits = device.limits();
            let largest = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
            let resident = ResidentCrossings::new(device, (&crossings.pairs, shift), crossings.shown(shift), (crossings.size, largest))
                .inspect_err(|reason| self.refused = Some((Arc::downgrade(&crossings.pairs), shift, reason.clone())))?;
            self.resident.insert(ts, resident);
        }
        self.resident.get(&ts).ok_or_else(|| "The padding across UV seams is not on the GPU.".into())
    }

    /// Bytes a buffer of `bytes` for texture set `ts`'s source words adds: nothing while the one it has is large enough
    pub(super) fn missing_words(&self, ts: usize, bytes: u64) -> u64 {
        bytes.saturating_sub(self.words.get(&ts).map_or(0, wgpu::Buffer::size))
    }

    /// Texture set `ts`'s buffer for the words of its reduced display's sources, `bytes` large
    pub(super) fn slot_words(&mut self, device: &wgpu::Device, ts: usize, bytes: u64) -> wgpu::Buffer {
        if let Some(buffer) = self.words.get(&ts).filter(|buffer| buffer.size() >= bytes) {
            return buffer.clone();
        }

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tc_seam_source_words"),
            size: bytes.max(4),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        self.words.insert(ts, buffer.clone());
        buffer
    }

    /// The pipeline that copies the composited sources' words out of a band
    pub(super) fn source_gather_pipeline(&mut self, device: &wgpu::Device) -> wgpu::ComputePipeline {
        if let Some(pipeline) = &self.source_gather {
            return pipeline.clone();
        }

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tc_seam_source_gather"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("../shaders/seam_source_gather/band.wgsl"), include_str!("../shaders/seam_source_gather.wgsl")).into(),
            ),
        });
        let pipeline = gather_pipeline(device, &module, "gather");
        self.source_gather = Some(pipeline.clone());
        pipeline
    }

    /// The update a composite of `regions` (set texels, none: the whole set) of texture set `ts`
    /// calls for in each display map of `maps`, a display halved `shift` times; None when it
    /// touches no padding texel. `occlusion`: the composite's seam occlusion output when the Orm
    /// map needs it.
    pub(super) fn plan(
        &mut self,
        device: &wgpu::Device,
        (ts, shift): (usize, u32),
        crossings: &SeamCrossings,
        regions: &[CompositeRegion],
        (maps, occlusion): (&[SeamMap<'_>], Option<&wgpu::Texture>),
    ) -> Result<Option<SeamUpdate>, String> {
        let Some(first) = maps.first() else { return Ok(None) };
        if crossings.pairs.is_empty() {
            return Ok(None);
        }

        // The display halves the set `shift` times (`display_dims`)
        let size = ((crossings.size.0 >> shift).max(1), (crossings.size.1 >> shift).max(1));
        let matches = |texture: &wgpu::Texture| (texture.width(), texture.height()) == size;
        if !matches(first.texture) || maps.iter().any(|map| !matches(map.texture)) || occlusion.is_some_and(|texture| !matches(texture)) {
            return Err("The display maps do not match the texture set's padding across UV seams.".into());
        }

        // The pairs live on the device once; an update selects its tiles' pairs
        let resident = self.resident_for(device, ts, shift, crossings)?;
        let Some(selected) = resident.select(device, regions)? else { return Ok(None) };
        let exact = match &resident.sources {
            Some(sources) => Some(match &selected.pairs {
                None => ExactSources {
                    pair_slots: sources.slots.clone(),
                    entries: sources.entries.clone(),
                    texels: sources.texels.texels.clone(),
                    regions: sources.regions.clone(),
                    slot_count: sources.texels.texels.len() as u32,
                },

                // An update copies the sources of its pairs, so only their tiles are composited
                Some(pairs) => {
                    let slots = sources.texels.slots_of(pairs);
                    let (entries, texels) = sources.entries_of(device, &slots)?;
                    let regions = SourceTexels::regions(texels.iter().copied(), crossings.size.0);
                    ExactSources {
                        pair_slots: sources.slots.clone(),
                        entries,
                        texels: Arc::new(texels),
                        regions,
                        slot_count: sources.texels.texels.len() as u32,
                    }
                }
            }),
            None => None,
        };
        Ok(Some(SeamUpdate { pairs: resident.pairs.clone(), values: resident.values.clone(), selected, exact }))
    }

    /// Copy the crossing padding texels `update` selects in each display map of `maps`, in its
    /// components that cross, adding them to `submitted`. `sources`: the full-resolution words of
    /// a reduced display's sources, every slot's words and the first word of the occlusion output.
    pub(super) fn draw(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        update: &SeamUpdate,
        (sources, words): (Option<&wgpu::Buffer>, (u32, u32)),
        (maps, occlusion): (&[SeamMap<'_>], Option<&wgpu::Texture>),
        submitted: &mut MipsDirty,
    ) -> Result<(), String> {
        let Some(first) = maps.first() else { return Ok(()) };
        let (width, height) = (first.texture.width(), first.texture.height());
        let (count, selected, pairs, values) = (update.selected.count, &update.selected.indices, &update.pairs, &update.values);
        let groups = count.div_ceil(GATHER_GROUP);
        let columns = groups.min(device.limits().max_compute_workgroups_per_dimension);
        let rows = groups.div_ceil(columns);
        let uniform = upload_composite_buffer(
            device,
            "tc_seam_crossing_params",
            bytemuck::cast_slice(&[count, width, height, columns * GATHER_GROUP]),
            wgpu::BufferUsages::UNIFORM,
        )?;

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tc_seam_crossing") });
        let occlusion_view = occlusion.map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        for map in maps {
            let (texture, components, multiplies) = (map.texture, map.components, map.multiplies);
            let occlusion_view = if multiplies { Some(occlusion_view.as_ref().ok_or("The seam occlusion output is missing.")?) } else { None };
            let source = texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: 0, mip_level_count: Some(1), ..Default::default() });
            let gathering = match (&update.exact, sources) {
                (Some(exact), Some(slot_words)) => {
                    let (words_per_slot, occlusion_word) = words;
                    let mode = match texture.format() {
                        wgpu::TextureFormat::Rgba8UnormSrgb => 0,
                        wgpu::TextureFormat::Rgba8Unorm => 1,
                        wgpu::TextureFormat::Rgba16Float => 2,
                        format => return Err(format!("The seam copy cannot read {format:?} sources.")),
                    };
                    let exact_words = upload_composite_buffer(
                        device,
                        "tc_seam_crossing_exact",
                        bytemuck::cast_slice(&[words_per_slot, map.first_word, mode, occlusion_word]),
                        wgpu::BufferUsages::UNIFORM,
                    )?;
                    let gather = self.exact_pipeline(device, multiplies);
                    let entries = [
                        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: values.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 5, resource: selected.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 6, resource: exact.pair_slots.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 7, resource: slot_words.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 8, resource: exact_words.as_entire_binding() },
                    ];
                    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("tc_seam_crossing_gather_exact"),
                        layout: &gather.get_bind_group_layout(0),
                        entries: &entries,
                    });
                    (gather, bindings)
                }
                _ => {
                    let gather = match occlusion_view {
                        Some(_) => self.gather_occlusion.get_or_insert_with(|| gather_pipeline(device, &self.module, "gather_occlusion")).clone(),
                        None => self.gather.clone(),
                    };
                    let mut entries = vec![
                        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&source) },
                        wgpu::BindGroupEntry { binding: 2, resource: pairs.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: values.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 5, resource: selected.as_entire_binding() },
                    ];
                    entries.extend(occlusion_view.map(|view| wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(view) }));
                    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("tc_seam_crossing_gather"),
                        layout: &gather.get_bind_group_layout(0),
                        entries: &entries,
                    });
                    (gather, bindings)
                }
            };
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_seam_crossing_gather"), timestamp_writes: None });
                pass.set_pipeline(&gathering.0);
                pass.set_bind_group(0, &gathering.1, &[]);
                pass.dispatch_workgroups(columns, rows, 1);
            }

            let scatter = self.scatter_pipeline(device, texture.format(), components, multiplies);
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }];
            entries.extend(occlusion_view.map(|view| wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(view) }));
            let placement = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tc_seam_crossing_place"),
                layout: &scatter.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tc_seam_crossing_place"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &source,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&scatter);
            pass.set_bind_group(0, &placement, &[]);
            pass.set_vertex_buffer(0, pairs.slice(..));
            pass.set_vertex_buffer(1, values.slice(..));
            pass.set_index_buffer(selected.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, 0..1);
        }
        queue.submit([encoder.finish()]);

        // The padding texels written, for the mip chain
        submitted.include(update.selected.written);
        Ok(())
    }

    /// The gather from a reduced display's sources, with the unmultiplied occlusion channel for the Orm map
    fn exact_pipeline(&mut self, device: &wgpu::Device, occlusion: bool) -> wgpu::ComputePipeline {
        let entry_point = if occlusion { "gather_exact_occlusion" } else { "gather_exact" };
        self.gather_exact[usize::from(occlusion)].get_or_insert_with(|| gather_pipeline(device, &self.module, entry_point)).clone()
    }

    fn scatter_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        components: wgpu::ColorWrites,
        multiplies: bool,
    ) -> wgpu::RenderPipeline {
        if let Some((_, pipeline)) = self.scatter.iter().find(|(key, _)| *key == (format, components, multiplies)) {
            return pipeline.clone();
        }

        let buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 0, shader_location: 0 }],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: VALUE_BYTES,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 1 }],
            }),
        ];
        let pipeline = device.cached_render_pipeline(wgpu::RenderPipelineDescriptor {
            label: Some("tc_seam_crossing_place"),
            layout: None,
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("place"), buffers: &buffers, compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(if multiplies { "fill_occlusion" } else { "fill" }),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: components })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        self.scatter.push(((format, components, multiplies), pipeline.clone()));
        pipeline
    }
}

fn gather_pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, entry_point: &'static str) -> wgpu::ComputePipeline {
    device.cached_compute_pipeline(wgpu::ComputePipelineDescriptor {
        label: Some(entry_point),
        layout: None,
        module,
        entry_point: Some(entry_point),
        compilation_options: Default::default(),
        cache: None,
    })
}
