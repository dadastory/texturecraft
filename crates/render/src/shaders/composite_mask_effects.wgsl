// Operation.ext.z flag of a soft comparison or colour selection (SOFT_MASK_EFFECT in gpu_composite_stack.rs)
const SOFT_MASK_EFFECT: u32 = 0x00000100u;

// Relative mask slots allow a separate copy for lit base-color preparation
fn mask_base(layer: Operation) -> u32 {
    if params.mask_view.x != 0u && layer.spatial.z == params.mask_view.x {
        mask_view_active = true;
        return params.mask_view.y;
    }

    mask_view_active = false;
    return layer.spatial.z;
}

// The mask's field slots (mask_base) while layer_stack evaluates it
var<private> mask_field_base: u32 = 0u;

// The mask before its effects: the layer's mask value, or the latest prepared field and the effects after it
fn mask_begin(layer: Operation, texel: LayerTexel, count: u32) {
    let start = params.program.x + layer.effects.x;
    var skip = 0u;
    var mask = layer.balance.y;
    preceding_field = 0xffffffffu;
    let base = mask_base(layer);
    if enable_spatial_fields && base != 0u {
        skip = previous_field(start, count);
        if skip != 0u {
            let field = base - 1u + layers[start + skip - 1u].spatial.x;
            preceding_field = field;
            mask = clamp(filter_value(field, texel.pixel).x, 0.0, 1.0);
        }
    }
    mask_field_base = base;
    stack_start = start;
    stack_step = skip;
    stack_fetched = false;
    stack_value = vec4(mask, 0.0, 0.0, 0.0);
}

fn is_inline_generator(effect: Operation) -> bool {
    return enable_generators && effect.ids.y >= 40u && effect.ids.y < 48u && (!enable_spatial_fields || effect.spatial.y == 0u);
}

// Request the next mask sample through the shared layer source
fn mask_read(layer: Operation, texel: LayerTexel, count: u32) -> StackRead {
    if stack_step >= count {
        stack_value = vec4(clamp(stack_value.x, 0.0, 1.0));
        return StackRead(READ_DONE, layer);
    }

    let effect = layers[stack_start + stack_step];
    if effect.ids.y == 16u {
        return StackRead(READ_NONE, effect);
    }

    // A package effect's image input, before the effect
    if !stack_fetched && is_extended_effect(effect.ids.y) && effect.effects.w != 0u {
        return StackRead(READ_CONTENT, layers[effect.effects.w - 1u]);
    }

    if is_fill_opcode(effect.ids.y) {
        return StackRead(READ_CONTENT, effect);
    }

    if is_inline_generator(effect) {
        return generator_next_read(effect);
    }

    return StackRead(READ_NONE, effect);
}

// Whether the mask's current effect is a generator whose ramp stack_apply computes
fn mask_generator_step(count: u32) -> bool {
    if stack_step >= count {
        return false;
    }

    return is_inline_generator(layers[stack_start + stack_step]);
}

// The mask's next effect with what mask_read asked for; a generator's ramp from stack_apply
fn mask_apply(layer: Operation, texel: LayerTexel, count: u32, sampled: vec4<f32>, generated: f32) {
    let effect = layers[stack_start + stack_step];
    var mask = stack_value.x;
    let fetch = !stack_fetched && is_extended_effect(effect.ids.y) && effect.effects.w != 0u;
    if effect.ids.y == 16u {
        stack_fetched = false;
        stack_step++;
        return;
    }

    var weight = effect.low.w;
    var result: f32;
    if fetch || is_fill_opcode(effect.ids.y) {
        if fetch {
            effect_input_cache = sampled;
            stack_fetched = true;
            return;
        }

        result = blend_scalar(u32(effect.balance.z), mask, sampled.x);
        weight *= sampled.a;
    } else if enable_generators && effect.ids.y >= 40u && effect.ids.y < 48u {
        var ramp: f32;
        if is_inline_generator(effect) {
            // Each source the generator reads was a step of its own before its ramp
            ramp = generated;
        } else {
            ramp = filter_value(mask_field_base - 1u + effect.spatial.y - 1u, texel.pixel).x;
        }
        if effect.spatial.z != 0u {
            // A generator's region is stored as mask values before later effects read it
            mask = clamp(mask, 0.0, 1.0);
            result = blend_scalar(u32(effect.balance.z), mask, finish_generator(effect, ramp));
            mask = clamp(lerp(mask, result, weight), 0.0, 1.0);
            stack_value = vec4(mask, 0.0, 0.0, 0.0);
            stack_fetched = false;
            stack_step++;
            return;
        }

        result = blend_scalar(u32(effect.balance.z), mask, finish_generator(effect, ramp));
    } else if is_extended_effect(effect.ids.y) {
        result = extended_mask_effect(effect, mask, texel);
    } else if effect.ids.y == COLOR_SELECTION_OPCODE {
        if (effect.ext.z & SOFT_MASK_EFFECT) != 0u {
            // Output, soft edge and background; a transparent background covers only the selection
            let selected = stack_color_selection(effect, texel);
            result = blend_scalar(u32(effect.balance.z), mask, selected.x);
            weight *= selected.y;
        } else {
            result = blend_scalar(u32(effect.balance.z), mask, color_selection(effect, texel.pixel));
        }
    } else if effect.ids.y == 37u {
        // A comparison blends its pass or fail into the mask like a fill
        var compared = scalar_filter(effect, mask);
        if (effect.ext.z & SOFT_MASK_EFFECT) != 0u {
            compared = stack_soft_compare(effect, mask);
        }
        result = blend_scalar(u32(effect.balance.z), mask, compared);
    } else {
        result = scalar_filter(effect, mask);
    }
    mask = lerp(mask, result, weight);
    stack_value = vec4(mask, 0.0, 0.0, 0.0);
    stack_fetched = false;
    stack_step++;
}
