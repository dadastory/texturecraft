// Match package opcode blocks and flag bytes to the Rust registration table

const FIRST_EXTENDED_EFFECT: u32 = 128u;
const END_EXTENDED_EFFECT: u32 = 192u;
const POINT_OPCODES_START: u32 = 128u;
const POINT_OPCODES_END: u32 = 144u;
const STACK_OPCODES_START: u32 = 144u;
const STACK_OPCODES_END: u32 = 152u;
const LIGHTING_OPCODES_START: u32 = 152u;
const LIGHTING_OPCODES_END: u32 = 160u;

// Flag bytes of Operation.ext.z
const POINT_OP_BITS: u32 = 0x000000ffu;
const STACK_OP_BITS: u32 = 0x0000ff00u;
const LIGHTING_OP_BITS: u32 = 0x00ff0000u;
const BRUSH_OP_BITS: u32 = 0xff000000u;

// The caller handles generators and effects separately from fills and patterns
fn is_fill_opcode(kind: u32) -> bool {
    return kind < 20u || (kind >= 48u && kind < FIRST_EXTENDED_EFFECT);
}

fn is_extended_effect(kind: u32) -> bool {
    return kind >= FIRST_EXTENDED_EFFECT && kind < END_EXTENDED_EFFECT;
}

// Parameter `index` of an operation from the side table (ProceduralInputs::pack_params)
fn param(op: Operation, index: u32) -> f32 {
    return bitcast<f32>(srgb[op.ext.x + index]);
}

// Raw word `index` of an operation from the side table (ProceduralInputs::pack_words)
fn param_word(op: Operation, index: u32) -> u32 {
    return srgb[op.ext.x + index];
}

// scalar_filter's default branch: the packages' opcodes, and x for every other opcode
fn extended_scalar_filter(op: Operation, x: f32) -> f32 {
    let kind = op.ids.y;
    if kind >= POINT_OPCODES_START && kind < POINT_OPCODES_END {
        return point_scalar_filter(op, x);
    }

    if kind >= STACK_OPCODES_START && kind < STACK_OPCODES_END {
        return stack_scalar_filter(op, x);
    }

    if kind >= LIGHTING_OPCODES_START && kind < LIGHTING_OPCODES_END {
        return lighting_scalar_filter(op, x);
    }

    return x;
}

// Content hooks return both color and coverage after applying opacity
fn extended_content_effect(effect: Operation, content: vec4<f32>, channel: u32, texel: LayerTexel) -> vec4<f32> {
    let kind = effect.ids.y;
    if kind >= POINT_OPCODES_START && kind < POINT_OPCODES_END {
        return point_content_effect(effect, content, channel, texel);
    }

    if kind >= STACK_OPCODES_START && kind < STACK_OPCODES_END {
        return stack_content_effect(effect, content, channel, texel);
    }

    if kind >= LIGHTING_OPCODES_START && kind < LIGHTING_OPCODES_END {
        return lighting_content_effect(effect, content, channel, texel);
    }

    return content;
}

// The caller mixes each mask hook result by its opacity
fn extended_mask_effect(effect: Operation, mask: f32, texel: LayerTexel) -> f32 {
    let kind = effect.ids.y;
    if kind >= PROBE_OPCODES_START && kind < END_EXTENDED_EFFECT {
        return probe_mask_effect(effect, texel);
    }

    if kind >= POINT_OPCODES_START && kind < POINT_OPCODES_END {
        return point_mask_effect(effect, mask, texel);
    }

    if kind >= STACK_OPCODES_START && kind < STACK_OPCODES_END {
        return stack_mask_effect(effect, mask, texel);
    }

    if kind >= LIGHTING_OPCODES_START && kind < LIGHTING_OPCODES_END {
        return lighting_mask_effect(effect, mask, texel);
    }

    return mask;
}

// Stack reads select the material below the layer or its own earlier operations
fn stack_at(effect: Operation, pixel: vec2<u32>) -> vec3<f32> {
    if reading_own_layer && effect.effects.y == 1u {
        return channel_default((effect.effects.z & 0xffffu) - 1u);
    }

    if effect.spatial.w == 0u {
        return vec3(0.0);
    }

    return filter_value(effect.spatial.w - 1u, pixel).rgb;
}

// The second captured channel supports paired metallic or specular material reads
fn stack_at_second(effect: Operation, pixel: vec2<u32>) -> vec3<f32> {
    if reading_own_layer && effect.effects.y == 1u {
        return channel_default((effect.effects.z >> 16u) - 1u);
    }

    if effect.spatial.z == 0u {
        return vec3(0.0);
    }

    return filter_value(effect.spatial.z - 1u, pixel).rgb;
}

// An own-mask view reads channel defaults while the lit material is being prepared
var<private> reading_own_layer: bool = false;

// Select the alternate field slots while evaluating the lit layer's first mask
var<private> mask_view_active: bool = false;

// Prepare This Layer content before the mask to avoid inlining content in mask evaluation
fn this_layer_content(effect: Operation, texel: LayerTexel) -> vec4<f32> {
    var slot = effect.effects.z;

    // The lit layer's first mask reads its Base Color without fields or material (mask_view)
    if mask_view_active && slot == params.mask_view.w {
        slot = params.mask_view.z;
    }
    if slot == 0u {
        return vec4(0.0);
    }

    let field = filter_value(slot - 1u, texel.pixel);
    let coverage = clamp(field.a, 0.0, 1.0);
    return vec4(select(vec3(0.0), field.rgb / coverage, coverage > 1e-5), coverage);
}

// Share the layer_source call site for an effect's image input
var<private> effect_input_cache: vec4<f32> = vec4(0.0);

// Scalar effects read the first component of the registered image input
fn effect_input(effect: Operation, texel: LayerTexel) -> f32 {
    if effect.effects.w == 0u {
        return 0.0;
    }

    return effect_input_cache.x;
}

// The effect's image input as colour (ProceduralInputs::register_color_input)
fn effect_input_color(effect: Operation, texel: LayerTexel) -> vec3<f32> {
    if effect.effects.w == 0u {
        return vec3(0.0);
    }

    return effect_input_cache.rgb;
}

// Sample stored ID colors without interpolation and wrap the UV
fn image_texel_nearest(image: u32, uv: vec2<f32>) -> vec4<f32> {
    if image == 0xffffffffu {
        return vec4(0.0);
    }

    let size = vec2<i32>(i32(srgb[image]), i32(srgb[image + 1u]));
    let pixel = vec2<i32>(floor(uv * vec2<f32>(size)));
    return material_image_texel(image, pixel, size);
}

// Brush mask images interpolate at the clamped edges
fn image_texel_bilinear_clamped(image: u32, uv: vec2<f32>) -> vec4<f32> {
    if image == 0xffffffffu {
        return vec4(0.0);
    }

    let size = vec2<i32>(i32(srgb[image]), i32(srgb[image + 1u]));
    let at = uv * vec2<f32>(size) - 0.5;
    let corner = floor(at);
    let t = at - corner;
    let last = size - 1;
    let low = clamp(vec2<i32>(corner), vec2(0), last);
    let high = clamp(vec2<i32>(corner) + 1, vec2(0), last);
    let top = mix(material_image_texel(image, low, size), material_image_texel(image, vec2(high.x, low.y), size), t.x);
    let bottom = mix(material_image_texel(image, vec2(low.x, high.y), size), material_image_texel(image, high, size), t.x);
    return mix(top, bottom, t.y);
}

// Only tests link the hook probes

// WGSL forbids any indirect call back into the originating hook

// Extended color effects use the Rust channel-slot ordering
fn extended_effect_color(op: Operation, c: vec3<f32>, channel: u32, surface: Surface, baked_ao: f32) -> vec3<f32> {
    let kind = op.ids.y;
    if kind >= POINT_OPCODES_START && kind < POINT_OPCODES_END {
        return point_effect_color(op, c, channel, surface, baked_ao);
    }

    if kind >= STACK_OPCODES_START && kind < STACK_OPCODES_END {
        return stack_effect_color(op, c, channel, surface, baked_ao);
    }

    if kind >= LIGHTING_OPCODES_START && kind < LIGHTING_OPCODES_END {
        return lighting_effect_color(op, c, channel, surface, baked_ao);
    }

    return c;
}
