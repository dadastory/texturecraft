use super::SECOND_GENERATOR_STAGE;
use super::{
    ANCHOR_PUBLISH_LAYER, ANCHOR_PUBLISH_MASK, ANCHOR_SOURCE, AnchorInputs, BTreeMap, BTreeSet, Channel, ChannelKind, CompositeRegion, ContentProgress,
    FIELD_WORDS, FIRST_EXTENDED_PATTERN, FIRST_GENERATOR, Filter, FilterStage, GENERATOR_STAGE, INPUT_COLOR, INPUT_LAYER, MASK_ANCHOR_STAGE, MASK_STAGE,
    MATERIAL_ANCHOR_STAGE, MAX_WHOLE_SET_STAGES, NEIGHBOURHOOD_OPCODE, NO_FIELDS, NeighbourhoodFilter, OWN_VIEW, Operation, ProceduralInputs, WholePass,
    WholeSet, channel_slot, effect_ranges, gpu_neighbourhood, layer_height, layer_run, own_material_base, packages, slot_kind, stack_reads, udim,
};

#[derive(Debug, Default)]
pub(super) struct FilterPlan {
    pub(super) stages: Vec<FilterStage>,
    pub(super) reach: u32,
    pub(super) anchor_slots: Vec<u32>,
    /// The operation index of the first input source (`bind_input_sources`), while compiling
    pub(super) input_base: u32,
}

impl FilterPlan {
    pub(super) fn compile(operations: &mut [Operation], layer_count: u32, inputs: &ProceduralInputs) -> Self {
        let reads_stack = operations.iter().skip(layer_count as usize).any(|op| stack_reads(op) != [0; 2]);
        if inputs.filters.is_empty() && inputs.generator_stages.is_empty() && inputs.anchors.reads.is_empty() && !reads_stack {
            return Self::default();
        }

        let mut plan = Self { input_base: (operations.len() - inputs.input_sources.len()) as u32, ..Self::default() };
        let (layers, effects) = operations.split_at_mut(layer_count as usize);
        let mut masks = BTreeMap::new();
        plan.anchor_slots.resize(inputs.anchors.reads.len(), 0);
        let mut stack_reads = BTreeMap::new();
        let mut read_effects = BTreeSet::new();
        let mut prepared = BTreeSet::new();
        for index in 0..layers.len() {
            let run = layer_run(&inputs.anchors.draw_ranges, index);
            if layers[index].ids[1] != ANCHOR_PUBLISH_LAYER {
                plan.bind_stack_reads(layers, effects, index, run.clone(), false, (&mut stack_reads, &mut read_effects));
            }
            let layer = &mut layers[index];
            if layer.ids[1] == ANCHOR_PUBLISH_LAYER {
                plan.add_anchor(layer.ids[2], index as u32, MATERIAL_ANCHOR_STAGE, &inputs.anchors, Some((layer.effects[0], layer.effects[1])));
                continue;
            }

            let [mask, mask_count, _, _] = layer.effects;

            // Prepare layer content before a mask that reads it, then capture the masked material
            if mask_count > 0 && !masks.contains_key(&mask) && effects.iter().skip(mask as usize).take(mask_count as usize).any(packages::mask_reads_own_layer)
            {
                let lit = own_material_base(layers, effects, run.clone());
                for own in run.clone() {
                    if lit == Some(own) {
                        plan.bind_stack_reads(layers, effects, own, run.clone(), false, (&mut stack_reads, &mut read_effects));
                    } else {
                        plan.add_layer_content(layers, effects, own, run.clone(), inputs, (&mut prepared, &mut stack_reads, &mut read_effects));
                    }
                }

                // A mask comparing its lit Base Color, which has stages: two masks (M1, M2)
                let base_stages = |base: usize| {
                    let [_, _, content, count] = layers[base].effects.map(|word| word as usize);
                    effects.iter().skip(content).take(count).any(|op| op.ids[1] == NEIGHBOURHOOD_OPCODE)
                };
                let reads_base = |base: usize| {
                    effects
                        .iter()
                        .skip(mask as usize)
                        .take(mask_count as usize)
                        .any(|op| packages::mask_reads_own_layer(op) && op.effects[0] == base as u32 + 1)
                };
                match lit.filter(|&base| base_stages(base) && reads_base(base)) {
                    Some(base) => {
                        let progress = (&mut prepared, &mut stack_reads, &mut read_effects);
                        let mask_base = plan.add_lit_mask_views(layers, effects, (index, base, run.clone()), (mask, mask_count), inputs, progress);
                        masks.insert(mask, mask_base);
                    }
                    None => {
                        plan.add_this_layer_reads(layers, effects, (mask, mask_count), lit, |_| true);
                    }
                }
            }

            // The mask stack's first slot plus one (0: no fields), read by `mask_begin`
            let mask_base = if mask_count == 0 {
                0
            } else {
                *masks.entry(mask).or_insert_with(|| {
                    let before = plan.stages.len();
                    plan.add_stack(effects, (mask, mask_count), (index as u32, None), None, inputs);
                    if plan.stages.len() != before { before as u32 + 1 } else { 0 }
                })
            };

            // The layer's own material is captured after its mask and its other channels' stacks
            plan.bind_stack_reads(layers, effects, index, run.clone(), true, (&mut stack_reads, &mut read_effects));
            plan.add_layer_content(layers, effects, index, run, inputs, (&mut prepared, &mut stack_reads, &mut read_effects));
            layers[index].spatial[2] = mask_base;
        }

        // Parallel channels share a footprint while chained anchor reads extend it
        if !inputs.anchors.reads.is_empty() {
            let mut draw_reach = BTreeMap::<(u32, bool), u32>::new();
            for stage in &plan.stages {
                let reach = draw_reach.entry((stage.layer, stage.preceding & MASK_STAGE != 0)).or_default();
                *reach = reach.saturating_add(stage.reach());
            }
            let across_layers = inputs.anchors.draw_ranges.iter().fold(0u32, |reach, range| {
                let layer = draw_reach.range((range.start, false)..(range.end, false)).map(|(_, reach)| *reach).max().unwrap_or(0);
                reach.saturating_add(layer)
            });
            plan.reach = plan.reach.max(across_layers);
        }

        // A stack read's field holds every layer below it at the texel, filters included
        if !stack_reads.is_empty() {
            let total = plan.stages.iter().fold(0u32, |sum, stage| sum.saturating_add(stage.reach()));
            plan.reach = plan.reach.max(total);
        }

        // The pre-pass resumes no anchor reads, and the band uniform addresses a few outputs
        let anchors = plan.stages.iter().any(FilterStage::anchors);
        let mut entries = 0;
        for stage in plan.stages.iter_mut().filter(|stage| stage.whole) {
            // P8: a stage's level stages share its entry, their results right after its own
            entries += usize::from(stage.level == 0);
            stage.whole = !anchors && entries <= MAX_WHOLE_SET_STAGES;
        }
        plan
    }

    /// The whole-set pre-pass, None when no stage is whole-set (every program before the
    /// packages mark one). Each whole-set stage takes the lower stages of its stack along.
    pub(super) fn whole_set(&self) -> Option<WholeSet> {
        let outputs: Vec<usize> = self.stages.iter().enumerate().filter(|(_, stage)| stage.whole).map(|(index, _)| index).collect();
        if outputs.is_empty() {
            return None;
        }

        let mut stacks = BTreeMap::<(u32, bool), (BTreeSet<usize>, Vec<usize>)>::new();
        for &output in &outputs {
            let stack = self.stages[output].stack();
            let lower = (0..=output).filter(|&index| {
                self.stages[index].stack() == stack && !self.stages[index].anchors() && self.stages[index].view == 0 && self.stages[index].mask_view == [0; 4]
            });
            let (stages, own) = stacks.entry(stack).or_default();
            stages.extend(lower);
            own.push(output);
        }
        let passes: Vec<WholePass> = stacks
            .into_values()
            .map(|(stages, outputs)| {
                let stages: Vec<usize> = stages.into_iter().collect();
                let reach = stages.iter().fold(0u32, |sum, &index| sum.saturating_add(self.stages[index].reach()));
                let topmost = stages.iter().rposition(|&index| self.stages[index].wrap);
                let past_edges = topmost.map_or(0, |top| stages[..=top].iter().fold(0u32, |sum, &index| sum.saturating_add(self.stages[index].reach())));
                let blur_fields = stages
                    .iter()
                    .map(|&index| {
                        let stage = &self.stages[index];
                        stage.filter.map_or(0, NeighbourhoodFilter::blur_fields).max(u32::from(stage.cell > 1))
                    })
                    .max()
                    .unwrap_or(0);
                WholePass { stages, outputs, reach, past_edges, blur_fields }
            })
            .collect();
        let mut stages: Vec<usize> = passes.iter().flat_map(|pass| pass.stages.iter().copied()).collect();
        stages.sort_unstable();
        let reach = passes.iter().map(|pass| pass.reach).max().unwrap_or(0);
        let entries = outputs.iter().enumerate().filter(|&(_, &output)| self.stages[output].level == 0).map(|(index, _)| index).collect();
        Some(WholeSet { stages, outputs, entries, reach, passes })
    }

    /// The halo of a band: every stack's reach, without the stages the whole-set pre-pass
    /// evaluates (their reach is the pre-pass's). The plan's reach without a pre-pass.
    pub(super) fn band_reach(&self, whole: Option<&WholeSet>) -> u32 {
        let Some(whole) = whole else { return self.reach };
        let mut stacks = BTreeMap::<(u32, bool), u32>::new();
        for (index, stage) in self.stages.iter().enumerate() {
            let reach = stacks.entry(stage.stack()).or_default();
            if !whole.stages.contains(&index) {
                *reach = reach.saturating_add(stage.reach());
            }
        }
        stacks.into_values().max().unwrap_or(0)
    }

    /// Bind the stack reads of layer operation `index`'s mask and content effects: an effect
    /// operation that sets `spatial[3]` to a channel slot plus one asks for the material of that
    /// channel at the texel, accumulated over every layer below its layer (`effects[1]` 0) or
    /// also over its layer's operations before Base Color (`effects[1]` 1, P6's material reads).
    /// A stage captures it (a material-anchor capture without a cut), `spatial[3]` becomes that
    /// stage's slot plus one (`stack_at` in WGSL), and `effects[0]` the layer's own operation of
    /// that channel plus one (0: none; `this_layer_content` in WGSL). P3: Compare reading This
    /// Layer and Layers Below; P6: lighting's material.
    ///
    /// A package effect (`packages::EXTENDED_EFFECTS`) may ask for a second channel in
    /// `spatial[2]` the same way, read with `stack_at_second` (P6: Stylized lighting's Metallic
    /// and Roughness, or Glossiness and Specular). It is bound like the first, up to the same
    /// operation, and shares a stage with any read of the same channel there; it gets no
    /// `this_layer_content`.
    ///
    /// With `own_material` false it binds the reads of operation `index`'s own effects that stop
    /// below the layer (`effects[1]` 0). With it true, at the layer's Base Color operation, it
    /// binds every read of the layer's material (each channel operation's copy), so the capture
    /// follows the layer's mask and the stacks of its other channels; a layer without a Base
    /// Color operation has nothing for them to read, and they read nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_stack_reads(
        &mut self,
        layers: &[Operation],
        effects: &mut [Operation],
        index: usize,
        run: std::ops::Range<usize>,
        own_material: bool,
        (stages, done): (&mut BTreeMap<(u32, Channel), u32>, &mut BTreeSet<usize>),
    ) {
        let base_color = (run.start..run.end).find(|&own| layers[own].ids[0] == channel_slot(Channel::BaseColor));
        let reads: BTreeSet<usize> = if own_material {
            if base_color.is_some_and(|base| base != index) {
                return;
            }

            // A set: operations sharing a content range list its effects once each
            run.clone()
                .flat_map(|own| effect_ranges(&layers[own]))
                .filter(|&effect| effects.get(effect).is_some_and(|op| stack_reads(op) != [0; 2] && op.effects[1] == 1))
                .collect()
        } else {
            effect_ranges(&layers[index]).filter(|&effect| effects.get(effect).is_some_and(|op| stack_reads(op) != [0; 2] && op.effects[1] != 1)).collect()
        };
        for effect in reads {
            if !done.insert(effect) {
                continue;
            }

            let op = &mut effects[effect];
            let until = if op.effects[1] == 1 { base_color } else { Some(run.start) };
            let Some(until) = until else {
                op.spatial[3] = 0;
                if packages::EXTENDED_EFFECTS.contains(&op.ids[1]) {
                    op.spatial[2] = 0;
                }
                continue;
            };

            let [first_read, second_read] = stack_reads(op);
            let mut bind = |read: u32| {
                let slot = read.checked_sub(1)?;
                let channel = Channel::ALL.into_iter().find(|&channel| channel_slot(channel) == slot)?;
                let stage = *stages.entry((until as u32, channel)).or_insert_with(|| {
                    self.stages.push(FilterStage {
                        layer: until as u32,
                        preceding: MATERIAL_ANCHOR_STAGE,
                        filter: None,
                        cell: 1,
                        anchor: Some((channel, u32::MAX, 0)),
                        input: 0,
                        input_kind: 0,
                        input2: 0,
                        wrap: false,
                        whole: false,
                        view: 0,
                        mask_view: [0; 4],
                        level: 0,
                    });
                    self.stages.len() as u32
                });
                Some((slot, stage))
            };

            // Keep the default channels visible to a mask reading its own layer
            if op.effects[1] == 1 && packages::EXTENDED_EFFECTS.contains(&op.ids[1]) {
                op.effects[2] = first_read | (second_read << 16);
            }
            let first_stage = bind(first_read);
            let second_stage = bind(second_read);
            op.spatial[3] = first_stage.map_or(0, |(_, stage)| stage);
            if packages::EXTENDED_EFFECTS.contains(&op.ids[1]) {
                op.spatial[2] = second_stage.map_or(0, |(_, stage)| stage);
            }
            if let Some((slot, _)) = first_stage {
                op.effects[0] = run.clone().find(|&own| layers[own].ids[0] == slot).map_or(0, |own| own as u32 + 1);
            }
        }
    }

    /// The layer's own content as its mask reads it (This Layer, `this_layer_content` in WGSL):
    /// one stage per read channel operation (`reads` picks which), prepared from its whole
    /// content stack before the mask stack, its slot plus one in the reading effect's
    /// `effects[2]`. The mask then reads a field instead of evaluating the content inline, which
    /// keeps the content's code out of the mask's (the driver inlines every call site).
    ///
    /// The lit Base Color `lit`: the CPU evaluates the mask with no lit material (`Texel::lit`
    /// is None while `node_mask` runs), so its own-material reads give the defaults there
    /// (`OWN_VIEW`) past its last field.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_this_layer_reads(
        &mut self,
        layers: &[Operation],
        effects: &mut [Operation],
        (mask, mask_count): (u32, u32),
        lit: Option<usize>,
        reads: impl Fn(u32) -> bool,
    ) -> BTreeMap<u32, u32> {
        let mut views = BTreeMap::<u32, u32>::new();
        for effect in mask as usize..(mask + mask_count) as usize {
            let Some(op) = effects.get(effect).filter(|op| packages::mask_reads_own_layer(op)) else { continue };
            let Some(own) = op.effects[0].checked_sub(1).filter(|&own| reads(own)) else { continue };
            let slot = *views.entry(own).or_insert_with(|| self.add_this_layer(layers, own, if lit == Some(own as usize) { OWN_VIEW } else { 0 }));
            effects[effect].effects[2] = slot;
        }
        views
    }

    /// A This Layer stage of layer operation `own` viewed as `view`: its slot plus one.
    pub(super) fn add_this_layer(&mut self, layers: &[Operation], own: u32, view: u32) -> u32 {
        self.stages.push(FilterStage {
            layer: own,
            preceding: layers[own as usize].effects[3],
            filter: None,
            cell: 1,
            anchor: None,
            input: 0,
            input_kind: 0,
            input2: 0,
            wrap: false,
            whole: false,
            view,
            mask_view: [0; 4],
            level: 0,
        });
        self.stages.len() as u32
    }

    /// A mask that compares its lit Base Color `base` (This Layer) on a layer whose Base Color
    /// has stages. The CPU (`fields_of`) builds the content fields first, Base Color last; the
    /// material its lighting reads lies under a first mask M1, whose This Layer reads the Base
    /// Color with no fields (its stages as identity, `Filter::point`) and no lit material. Then
    /// it builds the mask field M2, whose This Layer resumes from the finished Base Color
    /// field; the composite uses M2. So: the other This Layer stages, the Base Color's view V1
    /// (`OWN_VIEW | NO_FIELDS`), M1 (a copy of the mask stack), the material's capture, the Base
    /// Color's stack, its view V2 (`OWN_VIEW`), and M2, the layer's mask stack. M1's stages and
    /// the capture read M1 and V1 in M2's and V2's place (`mask_view`). Returns M2's base plus one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_lit_mask_views(
        &mut self,
        layers: &mut [Operation],
        effects: &mut [Operation],
        (index, base, run): (usize, usize, std::ops::Range<usize>),
        (mask, mask_count): (u32, u32),
        inputs: &ProceduralInputs,
        (prepared, stages, done): ContentProgress,
    ) -> u32 {
        self.add_this_layer_reads(layers, effects, (mask, mask_count), None, |own| own as usize != base);
        let first_view = self.add_this_layer(layers, base as u32, OWN_VIEW | NO_FIELDS);
        let first_mask = self.stages.len();
        self.add_stack(effects, (mask, mask_count), (index as u32, None), None, inputs);
        let first_end = self.stages.len();
        self.bind_stack_reads(layers, effects, base, run.clone(), true, (stages, done));
        let capture_end = self.stages.len();
        self.add_layer_content(layers, effects, base, run, inputs, (prepared, stages, done));
        let views = self.add_this_layer_reads(layers, effects, (mask, mask_count), Some(base), |own| own as usize == base);
        let view = views.get(&(base as u32)).copied();
        let mask_base = self.stages.len();
        let copy: Vec<FilterStage> = self.stages[first_mask..first_end].to_vec();
        self.stages.extend(copy);
        let mask_view = [mask_base as u32 + 1, first_mask as u32 + 1, first_view, view.unwrap_or(0)];
        for stage in &mut self.stages[first_mask..capture_end] {
            stage.mask_view = mask_view;
            stage.whole = false;
        }
        if first_end == first_mask { 0 } else { mask_base as u32 + 1 }
    }

    /// The stack reads and the content stack of layer operation `index`, once: its first stage
    /// and whether it has any in the layer's `spatial[0..2]`. A Normal operation whose stack has a
    /// Height To Normal stage reads its layer's own Height operation (`INPUT_LAYER`), whose stack
    /// goes first so the Normal stage's prepare pass reads prepared Height fields.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_layer_content(
        &mut self,
        layers: &mut [Operation],
        effects: &mut [Operation],
        index: usize,
        run: std::ops::Range<usize>,
        inputs: &ProceduralInputs,
        (prepared, stages, done): ContentProgress,
    ) {
        if !prepared.insert(index) {
            return;
        }

        let height = layer_height(layers, effects, index, run.clone(), inputs);
        if let Some(height) = height.filter(|&height| height != index) {
            self.add_layer_content(layers, effects, height, run.clone(), inputs, (prepared, stages, done));
        }
        self.bind_stack_reads(layers, effects, index, run, false, (stages, done));
        let [_, _, content, content_count] = layers[index].effects;
        let first = self.stages.len();
        self.add_stack(effects, (content, content_count), (index as u32, height.map(|height| height as u32)), Some(slot_kind(layers[index].ids[0])), inputs);
        layers[index].spatial[..2].copy_from_slice(&[first as u32, u32::from(first != self.stages.len())]);
    }

    pub(super) fn add_anchor(&mut self, publication: u32, layer: u32, preceding: u32, inputs: &AnchorInputs, material: Option<(u32, u32)>) {
        for (read, &(producer, channel)) in inputs.reads.iter().enumerate().filter(|(_, (producer, _))| *producer == publication) {
            debug_assert_eq!(producer, publication);
            self.anchor_slots[read] = self.stages.len() as u32 + 1;
            self.stages.push(FilterStage {
                layer,
                preceding,
                filter: None,
                cell: 1,
                anchor: material.map(|(first, cut)| (channel, first, cut)),
                input: 0,
                input_kind: 0,
                input2: 0,
                wrap: false,
                whole: false,
                view: 0,
                mask_view: [0; 4],
                level: 0,
            });
        }
    }

    pub(super) fn bind_anchors(&self, operations: &mut [Operation]) {
        for operation in operations.iter_mut().filter(|op| op.ids[1] == ANCHOR_SOURCE && op.ids[2] != 0) {
            operation.ids[2] = self.anchor_slots[operation.ids[2] as usize - 1];
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// The stages of one effect stack: a mask's when `channel` is None, else the content of a
    /// channel of that kind (the stage context the packages' stages read).
    /// `height` is the layer's own Height operation a Height To Normal stage reads (`layer_height`).
    pub(super) fn add_stack(
        &mut self,
        effects: &mut [Operation],
        (start, count): (u32, u32),
        (layer, height): (u32, Option<u32>),
        channel: Option<ChannelKind>,
        inputs: &ProceduralInputs,
    ) {
        let mask = channel.is_none();
        let first = self.stages.len();
        let mut reach: u32 = 0;
        for (preceding, effect) in effects.iter_mut().skip(start as usize).take(count as usize).enumerate() {
            if mask && effect.ids[1] == ANCHOR_PUBLISH_MASK {
                self.add_anchor(effect.ids[2], layer, preceding as u32 | MASK_STAGE | MASK_ANCHOR_STAGE, &inputs.anchors, None);
                continue;
            }

            if (FIRST_GENERATOR..FIRST_EXTENDED_PATTERN).contains(&effect.ids[1]) && effect.spatial[1] != 0 {
                let generator = effect.spatial[1] as usize - 1;
                let (filter, cell) = inputs.generator_stages[generator];

                // Mask field offsets are relative to the first stage of the mask stack
                effect.spatial[1] = (self.stages.len() - first) as u32 + 1;
                reach = reach.saturating_add(filter.map_or(0, NeighbourhoodFilter::reach));
                if cell > 1 {
                    reach = reach.saturating_add(cell * 2);
                }

                // P8: the generator at each further UV tile scale follows its base stage
                let levels = inputs.generator_levels.get(generator).map_or(&[][..], Vec::as_slice);
                for (level, &(filter, cell)) in std::iter::once(&(filter, cell)).chain(levels).enumerate() {
                    self.stages.push(FilterStage {
                        layer,
                        preceding: preceding as u32 | MASK_STAGE | GENERATOR_STAGE,
                        filter,
                        cell,
                        anchor: None,
                        input: 0,
                        input_kind: 0,
                        input2: 0,
                        wrap: false,
                        whole: false,
                        view: 0,
                        mask_view: [0; 4],
                        level: level as u32,
                    });
                }

                // P1: a section adjusted between two blurs runs a second stage, which the generator reads
                if let Some(second) = inputs.generator_second_stages.get(&generator) {
                    effect.spatial[1] = (self.stages.len() - first) as u32 + 1;
                    reach = reach.saturating_add(second.first().copied().flatten().map_or(0, NeighbourhoodFilter::reach));
                    for (level, &filter) in second.iter().enumerate() {
                        self.stages.push(FilterStage {
                            layer,
                            preceding: preceding as u32 | MASK_STAGE | GENERATOR_STAGE | SECOND_GENERATOR_STAGE,
                            filter,
                            cell: 1,
                            anchor: None,
                            input: 0,
                            input_kind: 0,
                            input2: 0,
                            wrap: false,
                            whole: false,
                            view: 0,
                            mask_view: [0; 4],
                            level: level as u32,
                        });
                    }
                }
                continue;
            }

            if effect.ids[1] != NEIGHBOURHOOD_OPCODE {
                continue;
            }

            let (effect_filter, opacity) = &inputs.filters[effect.ids[2] as usize];
            let Some(filter) = NeighbourhoodFilter::new(effect_filter, inputs.resolution, inputs.longest_side, *opacity, channel) else { continue };

            // P8: the same filter at each further UV tile scale, each a stage after this one
            let level_filters = udim::level_filters(effect_filter, filter, (*opacity, channel), inputs);
            let slot = self.stages.len();
            let whole = filter.whole_set(inputs.resolution);
            effect.spatial[0] = (slot - first) as u32;
            let preceding = preceding as u32 | if mask { MASK_STAGE } else { 0 };

            // Height To Normal on a normal channel samples the layer's own height
            let (input, input_kind) = match height.filter(|_| matches!(inputs.filters[effect.ids[2] as usize].0, Filter::HeightToNormal(_))) {
                Some(height) => (height + 1, INPUT_LAYER),
                None => {
                    let input = effect.effects[3];
                    let color = input != 0 && inputs.color_inputs.contains(&input.saturating_sub(self.input_base));
                    (input, if color { INPUT_COLOR } else { 0 })
                }
            };

            // The pre-pass carries the lower stages of the stage's own stack only, not the Height's
            let whole = whole && input_kind != INPUT_LAYER;

            // P4: Blur and Bevel with Wrap read the set periodically past its edges
            let wrap = gpu_neighbourhood::box_family::wraps(filter);
            let input2 = effect.effects[2];
            for (level, filter) in std::iter::once(filter).chain(level_filters).map(Some).enumerate() {
                self.stages.push(FilterStage {
                    layer,
                    preceding,
                    filter,
                    cell: 1,
                    anchor: None,
                    input,
                    input_kind,
                    input2,
                    wrap,
                    whole,
                    view: 0,
                    mask_view: [0; 4],
                    level: level as u32,
                });
            }
            reach = reach.saturating_add(filter.reach());
        }
        self.reach = self.reach.max(reach);
    }

    /// The update `region` grown by the stages' reach on a set of `size`; None (a full update)
    /// when a wrapping stage's reach crosses the set's edge, as an edit there changes the
    /// opposite edge too
    pub(super) fn expand(&self, region: Option<CompositeRegion>, (width, height): (u32, u32)) -> Option<CompositeRegion> {
        let region = region?;
        let crosses = |min: u32, max: u32, side: u32| min < self.reach || max.saturating_add(self.reach) > side;
        if self.wraps() && (crosses(region.min[0], region.max[0], width) || crosses(region.min[1], region.max[1], height)) {
            return None;
        }

        Some(region.expanded(self.reach))
    }

    pub(super) fn words(&self, area: u64, field_words: u32) -> u64 {
        if self.stages.is_empty() { 0 } else { (self.stages.len() as u64 + 3) * u64::from(field_words) * area }
    }

    /// Whether a stage wraps: the fields then extend by the halo past the set's edges, with an
    /// origin below zero, and the prepare pass fills the wrapping stages periodically there.
    pub(super) fn wraps(&self) -> bool {
        self.stages.iter().any(|stage| stage.wrap)
    }

    /// Words per field texel: four premultiplied components and the UV coverage, plus a sixth
    /// word when a stage carries an input ([`FilterStage::input`]), or three when one reads its
    /// input as colour. One stride for every field of the program; the shaders read it from the
    /// uniform, never from a literal.
    pub(super) fn field_words(&self) -> u32 {
        if self.stages.iter().any(|stage| stage.input2 != 0) {
            FIELD_WORDS + 6
        } else if self.stages.iter().any(|stage| stage.input_kind == INPUT_COLOR) {
            FIELD_WORDS + 3
        } else if self.stages.iter().any(|stage| stage.input != 0) {
            FIELD_WORDS + 1
        } else {
            FIELD_WORDS
        }
    }
}
