use texturecraft_core::{BlendMode, Channel, Layer, LayerId, Mask, MaskBackground, Project};

use super::probe_stack::ProbeStack;
use super::{CompositeProgram, FlattenInputs};

/// What a probe draws: its document, what draws the shown target, the copies of paint layers
/// with the layer whose painted pixels they read, and the folders it draws whole
pub(super) struct FlattenProbe {
    project: Project,
    pub(super) drawn: Option<LayerId>,
    aliases: Vec<(LayerId, LayerId)>,
    open: Vec<LayerId>,
}

impl FlattenProbe {
    /// `project` whose texture set `ts` draws only `shown` and the folders holding `target` (a shown
    /// target folder with its contents). The probes change copies, never the layers themselves, so
    /// every instance elsewhere (of the target, of a folder holding it or of the layer it draws) keeps
    /// drawing them as they are. The holding folders' copies draw in place, whole: visible, their masks
    /// publishing their anchor points but hiding nothing, every channel at Normal full opacity, and
    /// listing only what the probe keeps. A shown `target` draws visible and `channels` of the layer it
    /// draws (`content`) blend Normal at full opacity; a folder draws whole too, or with `masked` with
    /// its mask (a white one when it has no enabled mask). The target and the folders holding it are forced
    /// visible, as the CPU's flatten forces them.
    pub(super) fn new(
        project: &Project,
        ts: usize,
        target: LayerId,
        shown: &[LayerId],
        (content, channels): (LayerId, &[Channel]),
        masked: bool,
    ) -> Result<Self, String> {
        let mut alone = project.clone();
        let set = alone.texture_set(ts).map_err(|error| error.to_string())?;
        let (set_channels, stack) = (set.channel_list(), set.stack.clone());
        let holding = holding_folders(project, target)?;
        if let Some(layer) = alone.layers.get_mut(&target) {
            layer.visible = true;
        }

        let mut aliases = Vec::new();
        let mut open = Vec::new();
        let drawn = shown.contains(&target).then(|| isolated_target(&mut alone, (target, content), channels, &mut aliases));
        if let Some(drawn) = drawn.filter(|&drawn| alone.content_layer(drawn).is_some_and(Layer::is_group)) {
            if masked {
                with_mask(&mut alone, drawn);
            } else {
                open.push(drawn);
            }
        }

        let probe = ProbeStack { holding: &holding, shown, target: (target, drawn), set_channels: &set_channels };
        let stack = probe.list(&mut alone, &stack, 0, &mut open);
        alone.texture_sets.get_mut(ts).ok_or("The texture set is missing.")?.stack = stack;

        Ok(Self { project: alone, drawn, aliases, open })
    }

    /// A probe's program; a paint layer's copy reads the layer's pixels (shared tiles, packed once)
    pub(super) fn compile(&self, inputs: &FlattenInputs<'_>) -> Result<CompositeProgram, String> {
        let mut pixels = std::borrow::Cow::Borrowed(inputs.pixels);
        for &(copy, layer) in &self.aliases {
            for channel in Channel::ALL {
                if let Some(image) = inputs.pixels.layer(layer, channel) {
                    pixels.to_mut().layers.insert((copy, channel), image.clone());
                }
            }
        }

        let mut program = CompositeProgram::try_compile_flatten(&self.project, &pixels, inputs.ts, &self.open)?;
        program.set_surface_inputs(inputs.mesh, inputs.gbuf, Some(inputs.baked))?;
        program.set_tile_images(inputs.images);
        Ok(program)
    }
}

/// Folder `id` with an enabled mask: its own, its source's, or a white one
fn with_mask(project: &mut Project, id: LayerId) {
    let owner = project.mask_owner(id);
    if project.layers.get(&owner).and_then(|layer| layer.mask.as_ref()).is_some_and(|mask| mask.enabled) {
        return;
    }

    if let Some(layer) = project.layers.get_mut(&id) {
        layer.mask = Some(Mask::new(MaskBackground::White));
    }
}

/// What draws in place of a shown `target`: a copy of the layer it draws (`content`) with `channels`
/// at Normal full opacity, so the content's other draws keep it as it is. A paint layer's copy
/// reads its pixels (`aliases`).
fn isolated_target(project: &mut Project, (target, content): (LayerId, LayerId), channels: &[Channel], aliases: &mut Vec<(LayerId, LayerId)>) -> LayerId {
    let Some(copy) = project.layers.get(&content).cloned() else { return target };
    let paint = matches!(copy.kind, texturecraft_core::LayerKind::Paint);
    let drawn = insert_copy(project, copy);
    if paint {
        aliases.push((drawn, content));
    }

    full_blend(project, drawn, channels);
    if target == content {
        return shown_layer(project, drawn);
    }

    // An instance, through any other instances, draws the content's copy
    let Some(mut copy) = project.layers.get(&target).cloned() else { return drawn };
    copy.kind = texturecraft_core::LayerKind::Instance { source: drawn };
    let copy = insert_copy(project, copy);
    shown_layer(project, copy)
}

/// `id` forced visible
fn shown_layer(project: &mut Project, id: LayerId) -> LayerId {
    if let Some(layer) = project.layers.get_mut(&id) {
        layer.visible = true;
    }
    id
}

/// Add `copy` under a new id and give that id
pub(super) fn insert_copy(project: &mut Project, mut copy: Layer) -> LayerId {
    copy.id = project.alloc_id();
    let id = copy.id;
    project.layers.insert(id, copy);
    id
}

/// The folders holding `id`, innermost first
fn holding_folders(project: &Project, id: LayerId) -> Result<Vec<LayerId>, String> {
    let mut holding = Vec::new();
    let mut parent = project.locate(id).ok_or("The layer is not in a stack.")?.1;
    for _ in 0..=texturecraft_core::project::MAX_DEPTH {
        let Some(folder) = parent else { break };
        holding.push(folder);
        parent = project.locate(folder).and_then(|(_, parent, _)| parent);
    }

    Ok(holding)
}

/// Channels `channels` of layer `id` blending Normal at full opacity
fn full_blend(project: &mut Project, id: LayerId, channels: &[Channel]) {
    let Some(layer) = project.layers.get_mut(&id) else { return };
    for (channel, blend) in &mut layer.channels {
        if channels.contains(channel) {
            blend.mode = BlendMode::Normal;
            blend.opacity = 1.0;
        }
    }
}
