use super::CompositeRegion;
use super::gathered_band::GatheredBand;
use super::gpu_compositor::upload_composite_buffer;

/// Invocations of one workgroup of `seam_source_gather.wgsl`
const GROUP: u32 = 64;

/// Display maps and the seam occlusion output: the kinds whose words the gather copies
const GATHERED_KINDS: usize = 9;

/// The sources of a reduced display's seam copy: the composite runs over `regions` at full
/// resolution, and each band's words at the source texels are copied out before the band's
/// working space is reused
pub(super) struct SourceGather<'a> {
    /// Rectangles of the set, in texels, holding the sources
    pub(super) regions: &'a [CompositeRegion],
    /// The set texels of the sources `entries` lists, ascending
    pub(super) texels: &'a [u32],
    /// (source texel, slot) per source
    pub(super) entries: &'a wgpu::Buffer,
    /// `words` per slot: every kind's words of the source texel
    pub(super) slot_words: &'a wgpu::Buffer,
    pub(super) pipeline: &'a wgpu::ComputePipeline,
    pub(super) set_width: u32,
}

impl SourceGather<'_> {
    /// Copy the words of the sources inside `band` out of `scratch` into their slots
    pub(super) fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scratch: &wgpu::Buffer,
        band: &GatheredBand<'_>,
    ) -> Result<(), String> {
        // The sources are ascending by texel, so a band's rows hold a run of them
        let first = self.texels.partition_point(|&texel| texel < band.origin[1].saturating_mul(self.set_width));
        let end = self.texels.partition_point(|&texel| texel < (band.origin[1] + band.size[1]).saturating_mul(self.set_width));
        let count = (end - first) as u32;
        if count == 0 {
            return Ok(());
        }

        let groups = count.div_ceil(GROUP);
        let columns = groups.min(device.limits().max_compute_workgroups_per_dimension);
        let rows = groups.div_ceil(columns);
        let mut words = vec![
            band.origin[0],
            band.origin[1],
            band.size[0],
            band.size[1],
            band.pitch,
            band.area,
            self.set_width,
            band.words,
            first as u32,
            count,
            columns * GROUP,
            0,
        ];
        for kind in 0..GATHERED_KINDS {
            let (offset, bytes) = band.kinds.get(kind).copied().flatten().unwrap_or((0, 0));
            words.extend([offset as u32, bytes / 4, 0, 0]);
        }
        let uniform = upload_composite_buffer(device, "tc_seam_source_band", bytemuck::cast_slice(&words), wgpu::BufferUsages::UNIFORM)?;
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tc_seam_source_gather"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: scratch.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.entries.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.slot_words.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("tc_seam_source_gather"), timestamp_writes: None });
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(columns, rows, 1);
        Ok(())
    }
}
