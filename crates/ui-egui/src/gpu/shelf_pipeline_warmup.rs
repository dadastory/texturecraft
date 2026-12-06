use std::sync::{Arc, OnceLock};

use texturecraft_engine::core::{Channel, Effect, EffectKind, Fill, Generator, GeneratorKind, Layer, LayerKind, Mask, MaskBackground, Project, TextureSet};
use texturecraft_render::gpu_composite::CompositeProgram;

/// Prepare two common material descriptions once. This needs no G-buffer, bake or rendered image.
#[derive(Default)]
pub(super) struct ShelfPipelineWarmup {
    ready: Arc<OnceLock<Arc<Vec<CompositeProgram>>>>,
    delivered: bool,
}

impl ShelfPipelineWarmup {
    pub(super) fn start(ctx: &egui::Context) -> Self {
        let warmup = Self::default();
        let ready = warmup.ready.clone();
        let ctx = ctx.clone();
        rayon::spawn(move || {
            let _ = ready.set(Arc::new(common_programs()));
            ctx.request_repaint();
        });
        warmup
    }

    pub(super) fn programs(&mut self) -> Option<Arc<Vec<CompositeProgram>>> {
        if self.delivered {
            return None;
        }

        let programs = self.ready.get()?.clone();
        self.delivered = true;
        Some(programs)
    }

    pub(super) fn reset(&mut self) {
        self.delivered = false;
    }
}

fn common_programs() -> Vec<CompositeProgram> {
    const SIDE: u32 = 128;
    let pixels = Default::default();
    let filter = texturecraft_engine::preview::filter_project("blur", SIDE);
    let mut generator = Project::new("Generator", "");
    generator.texture_sets.push(TextureSet::new("Preview", 0, SIDE));
    let mut layer = Layer::new(generator.alloc_id(), "Fill", LayerKind::Fill(Fill::default()), &[Channel::BaseColor]);
    let mut mask = Mask::new(MaskBackground::Black);
    mask.effects.push(Effect::new(generator.alloc_id(), EffectKind::Generator(Generator::new(GeneratorKind::Dirt))));
    layer.mask = Some(mask);
    let generator = generator.insert_layer(0, layer, None, false).ok().map(|_| generator);
    [filter, generator].into_iter().flatten().filter_map(|project| CompositeProgram::compile(&project, &pixels, 0)).collect()
}
