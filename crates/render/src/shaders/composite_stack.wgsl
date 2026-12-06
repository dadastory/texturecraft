// Keep stack hook signatures compatible with the compositor stub

// A P3 opcode (144..152) on a scalar channel or a mask value
fn stack_scalar_filter(op: Operation, x: f32) -> f32 {
    return x;
}

// A P3 opcode on a content channel; channel is the destination slot
fn stack_effect_color(op: Operation, c: vec3<f32>, channel: u32, surface: Surface, baked_ao: f32) -> vec3<f32> {
    return c;
}

// Handle coverage changes before applying the content effect's opacity
fn stack_content_effect(effect: Operation, content: vec4<f32>, channel: u32, texel: LayerTexel) -> vec4<f32> {
    let filtered = stack_effect_color(effect, content.rgb, channel, texel.surface, texel.baked.x);
    return vec4(content.rgb + (filtered - content.rgb) * effect.low.w, content.a);
}

// Return the stack effect result before mixing in its opacity
fn stack_mask_effect(effect: Operation, mask: f32, texel: LayerTexel) -> f32 {
    if effect.ids.y == STACK_LAYER_COMPARE {
        // A comparison blends its pass or fail into the mask like a fill
        return blend_scalar(u32(effect.balance.z), mask, stack_layer_compare(effect, mask, texel));
    }

    return stack_scalar_filter(effect, mask);
}

// A mask comparison reading layers (LAYER_COMPARE in gpu_composite_stack.rs)
const STACK_LAYER_COMPARE: u32 = 144u;

// Side codes in ids.w, four bits each, left side first (the *_SIDE constants in Rust)
const STACK_SIDE_BITS: u32 = 4u;
const STACK_SIDE_MASK: u32 = 15u;
const STACK_MASK_SIDE: u32 = 0u;
const STACK_CONSTANT_SIDE: u32 = 1u;
const STACK_THIS_LAYER_SIDE: u32 = 3u;

// The compared channel's kind in ids.w from bit 8 (the *_KIND constants in Rust)
const STACK_KIND_SHIFT: u32 = 8u;
const STACK_KIND_MASK: u32 = 255u;
const STACK_SCALAR_KIND: u32 = 1u;
const STACK_SIGNED_KIND: u32 = 2u;

// One side of a layer comparison (compare_side in the CPU's eval.rs)
fn stack_compare_side(op: Operation, side: u32, mask: f32, texel: LayerTexel) -> f32 {
    if side == STACK_MASK_SIDE {
        return mask;
    }

    if side == STACK_CONSTANT_SIDE {
        return op.low.x;
    }

    // Where the layer is empty or thin it shows the stack below it
    var read = stack_at(op, texel.pixel);
    if side == STACK_THIS_LAYER_SIDE {
        let own = this_layer_content(op, texel);
        read = read + (own.rgb - read) * own.a;
    }

    // Colours and normal maps compare their luminance, signed values their place in 0..1
    let kind = (op.ids.w >> STACK_KIND_SHIFT) & STACK_KIND_MASK;
    if kind == STACK_SCALAR_KIND {
        return read.x;
    }

    if kind == STACK_SIGNED_KIND {
        return read.x * 0.5 + 0.5;
    }

    return luminance(read);
}

// A comparison of two sides (CompareOp::mask), low.z the ramp's width past the edge (0: hard)
fn stack_layer_compare(op: Operation, mask: f32, texel: LayerTexel) -> f32 {
    let left = stack_compare_side(op, op.ids.w & STACK_SIDE_MASK, mask, texel);
    let right = stack_compare_side(op, (op.ids.w >> STACK_SIDE_BITS) & STACK_SIDE_MASK, mask, texel);
    var past = op.low.y - abs(left - right);
    if op.ids.z == 0u {
        past = right - left;
    }
    if op.ids.z == 2u {
        past = left - right;
    }
    let width = op.low.z;
    if width <= 0.0 {
        let passes = select(past > 0.0, past >= 0.0, op.ids.z == 1u);
        return select(0.0, 1.0, passes);
    }

    var ramp = past / width;
    if op.ids.z == 1u {
        ramp += 1.0;
    }
    return clamp(ramp, 0.0, 1.0);
}

// A mask comparison with a soft edge (CompareOp::mask), low.z the ramp's width past the edge
fn stack_soft_compare(op: Operation, mask: f32) -> f32 {
    let width = op.low.z;
    if op.ids.z == 0u {
        return clamp((op.low.x - mask) / width, 0.0, 1.0);
    }

    if op.ids.z == 2u {
        return clamp((mask - op.low.x) / width, 0.0, 1.0);
    }

    return clamp(1.0 + (op.low.y - abs(mask - op.low.x)) / width, 0.0, 1.0);
}

// The ID map flag of a colour selection (ID_MAP_IMAGE in gpu_composite_stack.rs)
const STACK_ID_MAP_IMAGE: u32 = 0x00000200u;

// A colour selection's gray and cover (ColorSelection::value), side table: image record, output, edge width, background (below 0: transparent)
fn stack_color_selection(effect: Operation, texel: LayerTexel) -> vec2<f32> {
    let output = param(effect, 1u);
    let width = param(effect, 2u);
    let background = param(effect, 3u);

    // The ID colour: the image's stored texel, or the baked map's; none where either is missing
    var has_id = params.id_bake.x != 0u;
    var color = vec3(0.0);
    if (effect.ext.z & STACK_ID_MAP_IMAGE) != 0u {
        let record = param_word(effect, 0u);
        has_id = record != 0xffffffffu;
        if has_id {
            color = image_texel_nearest(record, texel.uv).rgb;
        }
    } else if has_id {
        // P8: no baked ID where a smaller UV tile leaves its block empty
        has_id = udim_bake_valid(texel.pixel);
        color = id_color_at(texel.pixel);
    }
    var amount = 0.0;
    if has_id && effect.procedural.z > 0u {
        var distance = 3.402823466e38;
        for (var i = 0u; i < effect.procedural.z; i++) {
            let at = effect.procedural.y + i * 3u;
            let picked = bitcast<vec3<f32>>(vec3(srgb[at], srgb[at + 1u], srgb[at + 2u]));
            let gap = abs(picked - color);
            distance = min(distance, max(gap.x, max(gap.y, gap.z)));
        }
        let past = distance - effect.low.x;
        if past <= 0.0 {
            amount = 1.0;
        } else if width > 0.0 {
            amount = clamp(1.0 - past / width, 0.0, 1.0);
        }
    }
    if background < 0.0 {
        return vec2(output, amount);
    }

    return vec2(background + (output - background) * amount, 1.0);
}
