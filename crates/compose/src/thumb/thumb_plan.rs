use super::{
    Inputs, LayerId, Project, ThumbImage, ThumbOutput, ThumbTarget, all_tiles, content_plan, encode_channel, encode_flat, flatten_layer, mask, mask_plan,
};

/// The project a thumbnail composites (only the requested layer drawn, forced visible at
/// Normal / 100 %, its effects cut after the previewed one) and what it reads of it
pub struct ThumbPlan {
    pub project: Project,
    /// The layer drawn (the one asked for, or the owner of a previewed effect)
    pub layer: LayerId,
    pub output: ThumbOutput,
}

impl ThumbPlan {
    /// The plan of `target` in texture set `texture_set`. None for an unknown layer or effect,
    /// a layer without that channel, or a mask that does not exist.
    pub fn new(project: &Project, texture_set: usize, target: ThumbTarget) -> Option<ThumbPlan> {
        match target {
            ThumbTarget::Content { layer, channel } => content_plan(project, texture_set, layer, channel, None),
            ThumbTarget::Mask { layer } => mask_plan(project, texture_set, layer, None),
            ThumbTarget::Stage { effect, channel } => {
                let (owner, _) = project.effect(effect)?;
                let in_mask = project.layers.get(&owner)?.mask.as_ref().is_some_and(|m| m.effects.iter().any(|e| e.id == effect));
                if in_mask { mask_plan(project, texture_set, owner, Some(effect)) } else { content_plan(project, texture_set, owner, channel, Some(effect)) }
            }
        }
    }

    /// Render this cut project on a square thumbnail G-buffer.
    pub fn render(&self, inp: &Inputs) -> Option<ThumbImage> {
        if inp.gbuf.width != inp.gbuf.height {
            return None;
        }

        let cut_inputs = Inputs { project: &self.project, preview: None, block_scales: inp.block_scales.clone(), ..*inp };
        let (width, height) = (inp.gbuf.width, inp.gbuf.height);
        match self.output {
            ThumbOutput::Mask(layer) => mask(&cut_inputs, layer),
            ThumbOutput::Flat(channel) => {
                let flat = flatten_layer(&cut_inputs, self.layer, &all_tiles(width, height))?;
                Some(encode_flat(&flat, channel, width, height))
            }
            ThumbOutput::Composite(channel) => {
                let comp = crate::eval::thumbnail::composite_layer(&cut_inputs, self.layer, channel)?;
                Some(encode_channel(&comp, channel, inp))
            }
        }
    }

    /// Whether the cut project draws only the requested layer (a layer reading the stack below
    /// keeps the whole stack)
    pub fn draws_alone(&self, texture_set: usize) -> bool {
        self.project.texture_sets.get(texture_set).is_some_and(|set| set.stack == [self.layer])
    }
}
