use super::{
    Arc, AtomicBool, BakedMaps, Composite, CompositeDevice, CompositeJob, DisplayKind, GpuFailure, ImageStore, Inputs, MaterialOverview, Mesh, Ordering,
    PixelStore, Project, UvGBuffer, all_tiles, composite_tiles, kinds_for, pack_overview,
};

/// An owned copy of what one texture set's overview reads, so it can be made off the UI thread
/// ([`OverviewSnapshot::render`])
pub struct OverviewSnapshot {
    pub(super) ts: usize,
    /// The set's size halved this many times (the overview's step is 2^shift texels)
    pub(super) shift: u32,
    /// The project as the viewport shows it (a soloed layer alone)
    pub(super) project: Project,
    pub(super) pixels: PixelStore,
    pub(super) baked: BakedMaps,
    pub(super) images: ImageStore,
    pub(super) mesh: Arc<Mesh>,
    /// The set's G-buffer at its full size
    pub(super) gbuf: Arc<UvGBuffer>,
    /// The coverage the viewport pads UV islands from, when it pads from one
    pub(super) padding: Option<Arc<UvGBuffer>>,
}

impl OverviewSnapshot {
    /// The overview composited on `device` when given (at the set's size halved by the
    /// overview's step, reading every step-th texel); without a device, or when it refuses the
    /// material, on the CPU. A device error is returned, not redone on the CPU. Once `cancel`
    /// is set the device stops before its next composite and nothing composites on the CPU.
    pub fn render(&self, device: Option<&dyn CompositeDevice>, cancel: Option<&AtomicBool>) -> Result<MaterialOverview, String> {
        if let Some(device) = device {
            match self.on_device(device, cancel) {
                Ok(overview) => return Ok(overview),
                Err(GpuFailure::Refused(_)) if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) => return Err("the overview was cancelled".into()),
                Err(GpuFailure::Refused(_)) => {}
                Err(GpuFailure::Device(error)) => return Err(error),
            }
        }

        if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
            return Err("the overview was cancelled".into());
        }

        self.on_cpu().ok_or_else(|| "the texture set no longer exists".to_string())
    }

    fn on_device(&self, device: &dyn CompositeDevice, cancel: Option<&AtomicBool>) -> Result<MaterialOverview, GpuFailure> {
        let set = self.project.texture_sets.get(self.ts).ok_or_else(|| GpuFailure::Refused("the texture set no longer exists".into()))?;
        let job = CompositeJob {
            project: &self.project,
            ts: self.ts,
            pixels: &self.pixels,
            mesh: &self.mesh,
            gbuf: &self.gbuf,
            baked: &self.baked,
            images: &self.images,
            shift: self.shift,
            padding: self.padding.as_ref().map(|coverage| (coverage, crate::session::DISPLAY_PADDING)),
            cancel,
        };
        let kinds: Vec<DisplayKind> = kinds_for(&set.channel_list()).collect();
        let (size, maps) = device.display_maps(&job, &kinds)?;

        // The renderer may halve the viewport's 256-texel overview again to fit the device
        if size.0 == 0 || size.1 == 0 || size.0.max(size.1) > 256 || maps.len() != kinds.len() {
            return Err(GpuFailure::Refused("the GPU overview is not the overview's size".into()));
        }

        Ok(MaterialOverview { size, maps: kinds.into_iter().zip(maps).collect() })
    }

    /// The overview on the CPU: the set's G-buffer sampled at block centres, composited with the
    /// reduced block scales and padded as the viewport pads
    pub(super) fn on_cpu(&self) -> Option<MaterialOverview> {
        let set = self.project.texture_sets.get(self.ts)?;
        let step = 1 << self.shift;
        let channels = set.channel_list();
        self.with_reduced_inputs(|inputs, gbuf| {
            let (width, height) = (gbuf.width, gbuf.height);
            let scales = inputs.block_scales.clone();
            let mut composite = Composite { block_scales: scales, ..Composite::with_size(&channels, width, height) };
            let tiles = all_tiles(width, height);
            composite_tiles(inputs, &mut composite, &tiles);
            let (block_width, block_height) = set.block_size();
            let block = ((block_width / step).max(1), (block_height / step).max(1));
            let has_coverage = gbuf.tri.iter().any(|&triangle| triangle != texturecraft_geom::NO_TRI);
            let padding = crate::session::DisplayPadding::new(&self.mesh, set, gbuf, has_coverage, block);
            padding.apply_to_tiles(&mut composite, &tiles);
            let maps = pack_overview(&composite, &self.baked, set.ao_mixing, &channels, &tiles);
            Some(MaterialOverview { size: (width, height), maps })
        })
    }

    pub(super) fn with_reduced_inputs<T>(&self, f: impl FnOnce(&Inputs, &Arc<UvGBuffer>) -> Option<T>) -> Option<T> {
        let set = self.project.texture_sets.get(self.ts)?;
        let (w, h) = set.size();
        let step = 1 << self.shift;
        let (width, height) = ((w / step).max(1), (h / step).max(1));
        let source = &self.gbuf;

        // Reuse the full UV raster to avoid traversing the mesh again for an overview
        let positions = (0..height).flat_map(|y| {
            (0..width).map(move |x| {
                let sx = ((x as u64 * 2 + 1) * w as u64 / (2 * width as u64)) as usize;
                let sy = ((y as u64 * 2 + 1) * h as u64 / (2 * height as u64)) as usize;
                sy * w as usize + sx
            })
        });
        let (tri, bary) =
            positions.map(|i| (source.tri.get(i).copied().unwrap_or(texturecraft_geom::NO_TRI), source.bary.get(i).copied().unwrap_or_default())).unzip();
        let gbuf = Arc::new(UvGBuffer { width, height, tri, bary, overlaps: 0, shared_surfaces: false });
        let scales = set.block_scales().at_reduced_resolution(step);
        let inputs = Inputs {
            project: &self.project,
            ts: self.ts,
            mesh: &self.mesh,
            gbuf: &gbuf,
            pixels: &self.pixels,
            baked: &self.baked,
            block_scales: scales,
            preview: None,
            images: &self.images,
            bounds: self.mesh.bounds(),
        };
        f(&inputs, &gbuf)
    }
}
