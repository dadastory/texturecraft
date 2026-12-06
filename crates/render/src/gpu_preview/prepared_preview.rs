use super::{Arc, CompositeProgram, DisplayKind, Output, PreviewFailure, PreviewInputs, ThumbOutput, UvGBuffer, refused};

use super::preview_compositor::PendingCopies;
use std::sync::{Mutex, PoisonError, Weak};

/// A preview's layer program, compiled on the CPU with its surface inputs: what
/// [`super::PreviewCompositor::run`] composites
pub struct PreparedPreview {
    pub(super) program: CompositeProgram,
    pub(super) ts: usize,
    pub(super) shift: u32,
    pub(super) sets: Vec<((u32, u32), usize)>,
    pub(super) materials: usize,
    pub(super) gbuf: Arc<UvGBuffer>,
    pub(super) output: Output,
    /// Identifies this preview's copies an asynchronous compositor collects on a later try
    pub(super) token: Arc<()>,
    readbacks: Mutex<Vec<Weak<PendingCopies>>>,
}

impl PreparedPreview {
    pub(super) fn track_readbacks(&self, pending: &Arc<PendingCopies>) {
        let pending = Arc::downgrade(pending);
        let mut registries = self.readbacks.lock().unwrap_or_else(PoisonError::into_inner);
        registries.retain(|registry| registry.strong_count() > 0);
        if !registries.iter().any(|registry| registry.ptr_eq(&pending)) {
            registries.push(pending);
        }
    }

    /// The display maps `kinds` of `inputs`
    pub fn maps(inputs: &PreviewInputs, kinds: &[DisplayKind]) -> Result<PreparedPreview, PreviewFailure> {
        let mut program = CompositeProgram::try_compile_region(inputs.project, inputs.pixels, inputs.ts, None).map_err(refused)?;
        if let Some((coverage, radius)) = inputs.padding {
            // As the surface below: a coverage grid of another size would be sliced past its end by banded rows
            let set = inputs.project.texture_set(inputs.ts).map_err(|error| refused(&error.to_string()))?;
            if (coverage.width, coverage.height) != set.size() {
                return Err(refused("the preview's padding coverage is not the texture set's size"));
            }

            program.set_coverage(coverage.clone(), radius);
        }
        Self::with(inputs, program, Output::Maps(kinds.to_vec()))
    }

    /// The layer thumbnail `thumb` of `inputs` (whose project is already cut to the layer)
    pub fn thumbnail(inputs: &PreviewInputs, thumb: ThumbOutput) -> Result<PreparedPreview, PreviewFailure> {
        let program = match thumb {
            ThumbOutput::Mask(layer) => CompositeProgram::try_compile_mask_preview(inputs.project, inputs.pixels, inputs.ts, layer, None, None),
            ThumbOutput::Flat(channel) => CompositeProgram::try_compile_thumbnail(inputs.project, inputs.pixels, inputs.ts, channel, true),
            ThumbOutput::Composite(channel) => CompositeProgram::try_compile_thumbnail(inputs.project, inputs.pixels, inputs.ts, channel, false),
        }
        .map_err(refused)?;
        Self::with(inputs, program, Output::Thumbnail { mask: matches!(thumb, ThumbOutput::Mask(_)) })
    }

    pub fn histogram(inputs: &PreviewInputs, output: ThumbOutput) -> Result<Self, PreviewFailure> {
        let mut prepared = Self::thumbnail(inputs, output)?;
        let color = matches!(output, ThumbOutput::Flat(channel) | ThumbOutput::Composite(channel) if channel.kind() == texturecraft_core::ChannelKind::Color);
        prepared.program.set_histogram_output();
        prepared.output = Output::Histogram { color };
        Ok(prepared)
    }

    pub(super) fn with(inputs: &PreviewInputs, mut program: CompositeProgram, output: Output) -> Result<PreparedPreview, PreviewFailure> {
        let set = inputs.project.texture_set(inputs.ts).map_err(|error| refused(&error.to_string()))?;
        if (inputs.gbuf.width, inputs.gbuf.height) != set.size() {
            return Err(refused("the preview's surface is not the texture set's size"));
        }

        program.set_surface_inputs(inputs.mesh, inputs.gbuf, Some(inputs.baked)).map_err(refused)?;
        program.set_tile_images(inputs.images);
        Ok(PreparedPreview {
            program,
            ts: inputs.ts,
            shift: inputs.shift,
            sets: inputs.project.texture_sets.iter().map(|set| (set.size(), set.material)).collect(),
            materials: inputs.project.texture_sets.iter().map(|set| set.material + 1).max().unwrap_or(1),
            gbuf: inputs.gbuf.clone(),
            output,
            token: Arc::new(()),
            readbacks: Mutex::default(),
        })
    }
}

impl Drop for PreparedPreview {
    fn drop(&mut self) {
        let owner = Arc::downgrade(&self.token);
        let registries = self.readbacks.get_mut().unwrap_or_else(PoisonError::into_inner);
        for pending in registries.iter().filter_map(Weak::upgrade) {
            pending.lock().unwrap_or_else(PoisonError::into_inner).retain(|(copied, _)| !copied.ptr_eq(&owner));
        }
    }
}
