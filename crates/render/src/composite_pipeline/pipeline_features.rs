use super::super::packages::{self, ShaderFlags};
use super::super::{
    ANCHOR_PUBLISH_LAYER, ANCHOR_SOURCE, COLOR_SELECTION_OPCODE, CompositeProgram, FIRST_EXTENDED_PATTERN, FIRST_GENERATOR, TILE_GENERATOR_OPCODE,
};
use crate::gpu_image_source::{DECAL_PROJECTION, IMAGE_SOURCE_OPCODE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct PipelineFeatures {
    pub(super) material_underlay: bool,
    pub(super) patterns: bool,
    pub(super) extended_patterns: bool,
    pub(super) tile_generator: bool,
    pub(super) authored_images: bool,
    pub(super) built_in_image_fills: bool,
    pub(super) mask_preview: bool,
    // A layer thumbnail's output mode (`CompositeProgram::set_thumbnail`), 0 for none
    pub(super) thumb: u32,
    pub(super) extended_blend_modes: bool,
    pub(super) generators: bool,
    // P1: an operation on the wear, section or light controls
    pub(super) generator_controls: bool,
    pub(super) curvature: bool,
    pub(super) sampled_generator_inputs: bool,
    pub(super) spatial: bool,
    pub(super) mask_effects: bool,
    pub(super) content_effects: bool,
    pub(super) height_mask: bool,
    pub(super) anchors: bool,
    pub(super) material_anchors: bool,
    pub(super) color_selection: bool,
    // P3b: a generator reads a whole-map field (gpu_generator_p3b.rs)
    pub(super) p3b_fields: bool,
    // P2: a generator reads Micro Details (gpu_generator_p2.rs)
    pub(super) generator_p2: bool,
    // P2: a capture program, whose Height display keeps the f32 value (the micro anchor heights)
    pub(super) capture: bool,
    // The GPU port packages' WGSL files compiled in full (gpu_composite_packages.rs)
    pub(super) packages: ShaderFlags,
}

impl PipelineFeatures {
    /// These features with the full brush package (`composite_brush.wgsl`)
    pub(super) fn with_brush(self) -> Self {
        Self { packages: self.packages.with_brush(), ..self }
    }

    pub(super) fn of(program: &CompositeProgram) -> Self {
        let mut features = Self {
            material_underlay: program.underlay.is_some(),
            authored_images: !program.material_images.is_empty(),
            mask_preview: program.is_mask_preview(),
            thumb: program.thumb[0],
            spatial: !program.filters.stages.is_empty(),
            packages: ShaderFlags::of(program),
            capture: program.micro.is_capture(),
            ..Self::default()
        };

        features.material_anchors = program.filters.stages.iter().any(|stage| stage.anchor.is_some());

        // A capture stage (an anchor or a stack read) runs the prepare pass's anchor path
        features.anchors |= features.material_anchors;
        for op in program.operations.iter().take(program.layer_count as usize).filter(|op| op.ids[1] != ANCHOR_PUBLISH_LAYER) {
            features.mask_effects |= op.effects[1] != 0;
            features.content_effects |= op.effects[3] != 0;
            features.height_mask |= op.constraints[2] != 0;
        }

        // Include sources referenced by generator overrides and mask preview fills
        for op in &program.operations {
            let kind = op.ids[1];

            // Only compile legacy image filtering when a fill or decal needs it
            features.built_in_image_fills |=
                features.authored_images && op.ext[1] == 0 && (kind == IMAGE_SOURCE_OPCODE || op.procedural[3] == DECAL_PROJECTION);
            features.extended_blend_modes |= op.balance[2] > 8.0;
            features.anchors |= kind == ANCHOR_SOURCE;
            features.color_selection |= kind == COLOR_SELECTION_OPCODE;
            features.p3b_fields |= super::super::p3b::reads_field(op);
            features.patterns |= matches!(kind, 1..=9 | 11..=13 | FIRST_EXTENDED_PATTERN..=TILE_GENERATOR_OPCODE);
            features.extended_patterns |= (FIRST_EXTENDED_PATTERN..TILE_GENERATOR_OPCODE).contains(&kind);
            features.tile_generator |= kind == TILE_GENERATOR_OPCODE;
            if (FIRST_GENERATOR..FIRST_EXTENDED_PATTERN).contains(&kind) {
                features.generators = true;
                features.curvature |= op.uv[1] != 0.0;

                // P1: the controls read the curvature levels and their detail sizes
                if kind < 47 && op.ext[0] != 0 {
                    features.generator_controls = true;
                    features.curvature = true;
                }
                features.generator_p2 |= op.uv[3] != 0.0;

                // P1's replaced inputs and P2's slots and grunge read source operations
                features.sampled_generator_inputs |= kind < 47 && ((op.effects[2] != 0 && op.ext[0] != 0) || op.uv[3] != 0.0);
                if let Some(source) = op.effects[3].checked_sub(1).and_then(|index| program.operations.get(index as usize)) {
                    features.sampled_generator_inputs |= source.ids[1] != 0;
                }
            }
        }

        features
    }

    pub(super) fn source(self, supports_curvature: bool, supports_id: bool, supports_fields: bool) -> String {
        fn include(enabled: bool, full: &'static str, stub: &'static str) -> &'static str {
            if enabled { full } else { stub }
        }

        // Omit inactive helpers before Mesa can inline them on GL
        let channel_defaults = super::super::channel_defaults_wgsl();
        [
            "override enable_authored_images: bool = false;\n             override enable_generators: bool = false;\n             override enable_curvature_detail: bool = false;\n             override enable_spatial_fields: bool = false;\n             override enable_anchor_reads: bool = false;\n             override composite_capture: bool = false;",
            include_str!("../shaders/noise.wgsl"),
            // Keep the gradient fallback when the program has no extended patterns
            include(
                self.extended_patterns,
                include_str!("../shaders/procedural_extra.wgsl"),
                "fn extended_pattern(kind: u32, p: vec3<f32>, seed: u32) -> f32 { return fract(p.x); }",
            ),
            include(
                self.tile_generator,
                include_str!("../shaders/tile_generator.wgsl"),
                "fn tile_generator(offset: u32, uv: vec2<f32>) -> f32 { return 0.0; }",
            ),
            include(
                self.patterns,
                include_str!("../shaders/composite_patterns.wgsl"),
                "fn procedural_value(layer: Operation, uv: vec2<f32>, surface: Surface) -> vec3<f32> { return layer.low.rgb; }",
            ),
            include(
                self.authored_images,
                include_str!("../shaders/material_image.wgsl"),
                "fn authored_image_value(layer: Operation, uv: vec2<f32>, surface: Surface) -> vec3<f32> { return layer.low.rgb; }\n                 fn decal_fill_point(layer: Operation, uv: vec2<f32>, surface: Surface) -> DecalPoint { return DecalPoint(uv, 1.0, true, vec4(layer.low.rgb, 1.0)); }\n                 fn material_image_at(image: u32, uv: vec2<f32>) -> vec4<f32> { return vec4(0.0); }\n                 fn material_image_texel(image: u32, pixel: vec2<i32>, size: vec2<i32>) -> vec4<f32> { return vec4(0.0); }\n                 const MISSING_IMAGE: u32 = 0xffffffffu;\n                 fn decode_image_sample(layer: Operation, rgb: vec3<f32>) -> vec3<f32> { return rgb; }",
            ),
            include_str!("../shaders/stencil_projection.wgsl"),
            include(
                self.curvature && supports_curvature,
                include_str!("../shaders/curvature_sample.wgsl"),
                "fn curvature_level_at(pixel: vec2<u32>, level: u32) -> f32 { return 0.0; }\n                 fn curvature_level_present(level: u32) -> bool { return false; }",
            ),
            include(
                self.curvature,
                include_str!("../shaders/composite_curvature_detail.wgsl"),
                "fn generator_curvature(effect: Operation, pixel: vec2<u32>, finest: f32, mode: u32, micro: f32) -> f32 { return 0.0; }",
            ),
            include(
                self.generator_p2 && self.curvature && supports_curvature,
                include_str!("../shaders/generator_p2_levels_read.wgsl"),
                "fn generator_level_at(effect: Operation, pixel: vec2<u32>, level: u32) -> f32 { return curvature_level_at(pixel, level); }",
            ),
            include(
                self.generator_p2 && supports_curvature,
                include_str!("../shaders/generator_p2.wgsl"),
                "fn generator_micro(effect: Operation, pixel: vec2<u32>, baked: vec3<f32>) -> vec3<f32> { return baked; }\n                 fn generator_texture(effect: Operation, texel: LayerTexel, signal: f32, position: vec3<f32>, normal: vec3<f32>) -> f32 { return signal; }\n                 fn generator_grunge(effect: Operation, texel: LayerTexel, position: vec3<f32>, normal: vec3<f32>) -> f32 { return 0.0; }\n                 fn p2_source_ops(effect: Operation, count: u32) -> u32 { return count; }",
            ),
            include(
                self.sampled_generator_inputs,
                "const GENERATOR_SAMPLED_INPUTS: bool = true;",
                "const GENERATOR_SAMPLED_INPUTS: bool = false;",
            ),
            include(
                self.generator_controls,
                include_str!("../shaders/generator_p1.wgsl"),
                "fn p1_generator_ramp(effect: Operation, texel: LayerTexel) -> f32 { return 0.0; }\n                 fn p1_finish_signal(effect: Operation, ramp: f32) -> f32 { return ramp; }\n                 fn p1_source_ops(op: Operation, count: u32) -> u32 { return count; }",
            ),
            include(
                self.p3b_fields && supports_fields,
                include_str!("../shaders/generator_p3b_sample.wgsl"),
                "fn p3b_field_ramp(effect: Operation, pixel: vec2<u32>) -> f32 { return 0.0; }",
            ),
            include(
                self.generators,
                include_str!("../shaders/composite_generators.wgsl"),
                "fn generator_ramp(effect: Operation, texel: LayerTexel) -> f32 { return 0.0; }\n                 fn finish_generator(effect: Operation, ramp: f32) -> f32 { return ramp; }\n                 fn generator_next_read(effect: Operation) -> StackRead { return StackRead(READ_NONE, effect); }\n                 fn generator_store_read(effect: Operation, sampled: vec4<f32>) -> bool { return false; }",
            ),
            include(self.generators, include_str!("../shaders/generator_p3a.wgsl"), ""),
            include(
                self.spatial,
                include_str!("../shaders/composite_spatial.wgsl"),
                "fn previous_field(start: u32, count: u32) -> u32 { return 0u; }\n                 fn filter_value(slot: u32, pixel: vec2<u32>) -> vec4<f32> { return vec4(0.0); }\n                 var<private> preceding_field: u32 = 0xffffffffu;\n                 fn preceding_stage_word(pixel: vec2<u32>) -> f32 { return 0.0; }\n                 var<private> generator_second_stage: bool = false;",
            ),
            include(
                self.color_selection && supports_id,
                include_str!("../shaders/id_sample.wgsl"),
                "fn id_color_at(pixel: vec2<u32>) -> vec3<f32> { return vec3(0.0); }",
            ),
            include(
                self.mask_effects,
                include_str!("../shaders/composite_mask_effects.wgsl"),
                "fn mask_begin(layer: Operation, texel: LayerTexel, count: u32) { stack_value = vec4(layer.balance.y); }\n                 fn mask_read(layer: Operation, texel: LayerTexel, count: u32) -> StackRead { return StackRead(READ_DONE, layer); }\n                 fn mask_apply(layer: Operation, texel: LayerTexel, count: u32, sampled: vec4<f32>, generated: f32) {}\n                 fn mask_generator_step(count: u32) -> bool { return false; }\n                 fn mask_base(layer: Operation) -> u32 { return layer.spatial.z; }",
            ),
            include(
                self.content_effects,
                include_str!("../shaders/composite_content_effects.wgsl"),
                "fn content_begin(layer: Operation, texel: LayerTexel, count: u32) { stack_step = 0u; }
                 fn content_read(layer: Operation, texel: LayerTexel, count: u32) -> StackRead {
                     return StackRead(select(READ_DONE, READ_CONTENT, stack_step == 0u), layer);
                 }
                 fn content_apply(layer: Operation, texel: LayerTexel, count: u32, sampled: vec4<f32>) {
                     stack_value = select(vec4(0.0), sampled, sampled.a > 0.0);
                     stack_step = 1u;
                 }",
            ),
            include(
                self.height_mask,
                include_str!("../shaders/composite_height_mask.wgsl"),
                "fn mask_height_op(layer: Operation, mask: f32) -> u32 { return 0u; }\n                 fn mask_with_height(layer: Operation, mask: f32, height: f32) -> f32 { return mask; }",
            ),
            include_str!("../shaders/composite_groups.wgsl"),
            include(
                self.material_underlay,
                include_str!("../shaders/material_underlay.wgsl"),
                "fn material_underlay_page(pixel: vec2<u32>) -> u32 { return 0u; }
                 fn underlay_value(page: u32, pixel: vec2<u32>, slot: u32, default_value: vec3<f32>) -> vec3<f32> { return default_value; }",
            ),
            include_str!("../shaders/decal_point.wgsl"),
            include_str!("../shaders/stack_read.wgsl"),
            include_str!("../shaders/composite.wgsl"),
        ]
        .into_iter()
        .chain(packages::shader_sources(self.packages))
        .chain(std::iter::once(channel_defaults.as_str()))
        .collect::<Vec<_>>()
        .join("\n")
    }

    pub(super) fn constants(self, grouped: bool) -> [(&'static str, f64); 10] {
        [
            ("enable_authored_images", f64::from(u8::from(self.built_in_image_fills))),
            ("enable_generators", f64::from(u8::from(self.generators))),
            ("enable_curvature_detail", f64::from(u8::from(self.curvature))),
            ("enable_spatial_fields", f64::from(u8::from(self.spatial))),
            ("enable_anchor_reads", f64::from(u8::from(self.anchors))),
            ("composite_groups", f64::from(u8::from(grouped))),
            ("composite_mask_preview", f64::from(u8::from(self.mask_preview))),
            ("enable_extended_blend_modes", f64::from(u8::from(self.extended_blend_modes))),
            ("composite_capture", f64::from(u8::from(self.capture))),
            ("composite_thumb", f64::from(self.thumb)),
        ]
    }
}
