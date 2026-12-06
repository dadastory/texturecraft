fn content_over(content: vec4<f32>, source: vec4<f32>, effect: Operation, channel: u32) -> vec4<f32> {
    let alpha = source.a * effect.low.w;
    if alpha <= 0.0 {
        return content;
    }

    var blended = source.rgb;
    if content.a > 0.0 {
        let mode = u32(effect.balance.z);
        if channel == 0u || (channel >= 7u && channel <= 11u) {
            blended = blend_rgb(mode, content.rgb, source.rgb);
        } else {
            blended = vec3(blend_scalar(mode, content.x, source.x));
        }
    }
    let coverage = alpha + content.a * (1.0 - alpha);
    let amount = alpha / max(coverage, 1e-5);
    return vec4(content.rgb + (blended - content.rgb) * amount, coverage);
}

// Whether layer_stack's next content step reads the layer's own base content
var<private> content_base: bool = false;

// Resume from the latest prepared field when one covers the earlier effects
fn content_begin(layer: Operation, texel: LayerTexel, count: u32) {
    let start = params.program.x + layer.effects.z;
    var skip = 0u;
    preceding_field = 0xffffffffu;
    if enable_spatial_fields && layer.spatial.y != 0u {
        skip = previous_field(start, count);
    }
    var content = vec4(0.0);
    var base = true;
    if skip != 0u {
        let field = layer.spatial.x + layers[start + skip - 1u].spatial.x;
        preceding_field = field;
        let filtered = filter_value(field, texel.pixel);
        let coverage = clamp(filtered.a, 0.0, 1.0);
        var color = vec3(0.0);
        if coverage > 1e-5 {
            color = filtered.rgb / coverage;
        }
        content = vec4(color, coverage);
        base = false;
        if content.a <= 0.0 && layer.spatial.w == 0u {
            content = vec4(0.0);
            stack_done = true;
        }
    }
    content_base = base;
    stack_start = start;
    stack_step = skip;
    stack_fetched = false;
    stack_value = content;
}

// The effect at the content's current step: the layer itself for its base content
fn content_effect(layer: Operation) -> Operation {
    if content_base {
        return layer;
    }

    return layers[stack_start + stack_step];
}

// Select the next base-content or effect sample
fn content_read(layer: Operation, texel: LayerTexel, count: u32) -> StackRead {
    if stack_done {
        return StackRead(READ_DONE, layer);
    }

    if !content_base && stack_step >= count {
        stack_value = vec4(stack_value.rgb, min(stack_value.a, 1.0));
        return StackRead(READ_DONE, layer);
    }

    // A package effect's image input, before the effect
    let effect = content_effect(layer);
    if !content_base && !stack_fetched && is_extended_effect(effect.ids.y) && effect.effects.w != 0u {
        return StackRead(READ_CONTENT, layers[effect.effects.w - 1u]);
    }

    if content_base || is_fill_opcode(effect.ids.y) {
        return StackRead(READ_CONTENT, effect);
    }

    return StackRead(READ_NONE, effect);
}

// Apply the sample or advance an effect that needs no read
fn content_apply(layer: Operation, texel: LayerTexel, count: u32, sampled: vec4<f32>) {
    let effect = content_effect(layer);
    var content = stack_value;
    let fetch = !content_base && !stack_fetched && is_extended_effect(effect.ids.y) && effect.effects.w != 0u;
    if content_base || fetch || is_fill_opcode(effect.ids.y) {
        let source = sampled;
        if fetch {
            effect_input_cache = source;
            stack_fetched = true;
            return;
        }

        if content_base {
            content_base = false;
            stack_value = source;
            if source.a <= 0.0 && layer.spatial.w == 0u {
                stack_value = vec4(0.0);
                stack_done = true;
            }

            return;
        }

        content = content_over(content, source, effect, layer.ids.x);
    } else if is_extended_effect(effect.ids.y) {
        content = extended_content_effect(effect, content, layer.ids.x, texel);
    } else if effect.ids.y != 39u {
        let filtered = effect_color(effect, content.rgb, layer.ids.x, texel.surface, texel.baked.x);
        content = vec4(content.rgb + (filtered - content.rgb) * effect.low.w, content.a);
    }
    stack_value = content;
    stack_fetched = false;
    stack_step++;
}
