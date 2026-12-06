use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::{
    BrushPipelineKey, LIBRARY_ALPHA_KIND,
    brush_compile::{BrushCompile, compile_brush_pipeline},
    brush_shader::BrushShader,
    smudge::SmudgePipelines,
};
use crate::PipelineCompiles;
use crate::compile_queue::Priority;
use crate::gpu_alpha::AlphaGenerator;

pub(crate) type StrokePipelines = (wgpu::ComputePipeline, Option<SmudgePipelines>, Option<Arc<AlphaGenerator>>);

/// Per-renderer GPU brush kernels with a common shader and input layout.
#[derive(Default)]
pub(crate) struct BrushCompiles {
    shader: Arc<Mutex<Option<BrushShader>>>,
    paint: BTreeMap<(u32, bool), BrushCompile<wgpu::ComputePipeline>>,
    smudge: BTreeMap<(u32, bool), BrushCompile<SmudgePipelines>>,
    library_tip: BrushCompile<Arc<AlphaGenerator>>,
}

impl BrushCompiles {
    pub(crate) fn get(
        &mut self,
        device: &wgpu::Device,
        compiles: &Arc<PipelineCompiles>,
        key: BrushPipelineKey,
        queued: Option<Priority>,
    ) -> Result<Option<StrokePipelines>, String> {
        let BrushPipelineKey { alpha_kind, shared_surfaces, smudge } = key;
        let variant = (alpha_kind, shared_surfaces);
        let shader = self.shader.clone();
        let paint = self
            .paint
            .entry(variant)
            .or_default()
            .get(device, compiles, queued, move |device| BrushShader::get(&shader, device)?.paint(device, alpha_kind, shared_surfaces))?;

        let smudge = if smudge {
            let shader = self.shader.clone();
            self.smudge
                .entry(variant)
                .or_default()
                .get(device, compiles, queued, move |device| BrushShader::get(&shader, device)?.smudge(device, alpha_kind, shared_surfaces))?
                .map(Some)
        } else {
            Some(None)
        };
        let library_tip = if alpha_kind == LIBRARY_ALPHA_KIND {
            self.library_tip
                .get(device, compiles, queued, |device| {
                    compile_brush_pipeline(device, "GPU library brush tip pipelines", || Arc::new(AlphaGenerator::new(device)))
                })?
                .map(Some)
        } else {
            Some(None)
        };
        Ok(paint.zip(smudge).zip(library_tip).map(|((paint, smudge), library_tip)| (paint, smudge, library_tip)))
    }
}
