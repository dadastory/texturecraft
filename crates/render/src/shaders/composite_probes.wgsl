// Test probes of the hooks above (opcodes 188..192, emitted only by the render crate's tests)
const PROBE_OPCODES_START: u32 = 188u;
// FXC needs an explicit return after the switch in the test probes.
fn probe_mask_effect(effect: Operation, texel: LayerTexel) -> f32 {
    var value: f32;
    switch effect.ids.y {
        case 188u: { value = this_layer_content(effect, texel).x; }
        case 189u: { value = stack_at(effect, texel.pixel).x; }
        case 190u: { value = image_texel_nearest(param_word(effect, 0u), texel.uv).x; }
        default: {
            if effect.ext.x != 0u {
                value = probe_late_hooks(effect, texel);
            } else {
                value = effect_input(effect, texel);
            }
        }
    }
    return value;
}

// Probe tangent, both stack reads, environment words, baked channels and clamped images
fn probe_late_hooks(effect: Operation, texel: LayerTexel) -> f32 {
    let selector = param_word(effect, 0u);
    var value = 0.25;
    switch selector {
        case 1u, 2u, 3u, 4u: { value = 0.5 + 0.5 * texel.surface.tangent[selector - 1u]; }
        case 5u: { value = stack_at_second(effect, texel.pixel).x; }
        case 6u: { value = bitcast<f32>(srgb[param_word(effect, 1u) + param_word(effect, 2u)]); }
        case 8u: { value = bitcast<f32>(baked_at(texel.pixel).x); }
        case 9u: { value = image_texel_bilinear_clamped(param_word(effect, 1u), texel.uv).x; }
        default: {
            if bake_has(BAKED_HEIGHT) {
                value = bitcast<f32>(baked_block_at(texel.pixel, 1u).x);
            }
        }
    }
    return value;
}
