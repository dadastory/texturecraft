// Keep live-brush signatures in sync with the compositor stub

// Apply coverage times opacity to the stored premultiplied paint
fn live_brush_paint(layer: Operation, stored: vec4<f32>, m: f32, projected: ProjectedBrush, pixel: vec2<u32>, uv: vec2<f32>) -> vec4<f32> {
    if (layer.ext.z & BRUSH_ERASE) != 0u {
        return erased_paint(layer, stored, m);
    }

    if (layer.ext.z & BRUSH_MASK_IMAGE) != 0u {
        return gray_over(stored, m, mask_image_gray(param_word(layer, 0u), uv));
    }

    return stored;
}

// gpu_composite_brush.rs BRUSH_ERASE and BRUSH_MASK_IMAGE
const BRUSH_ERASE: u32 = 0x01000000u;
const BRUSH_MASK_IMAGE: u32 = 0x02000000u;

// The weights of core's lum, which MaskGray::at reads an image's gray with
const MASK_GRAY_WEIGHTS: vec3<f32> = vec3(0.3, 0.59, 0.11);

// MaskGray::at: the image laid once over the texture, read at the texel centre
fn mask_image_gray(image: u32, uv: vec2<f32>) -> f32 {
    return clamp(dot(image_texel_bilinear_clamped(image, uv).rgb, MASK_GRAY_WEIGHTS), 0.0, 1.0);
}

// The paint crate's mask commit of one gray: premultiplied over in its 16-bit encoding
fn gray_over(stored: vec4<f32>, m: f32, gray: f32) -> vec4<f32> {
    let remaining = 1.0 - m;
    let premultiplied = gray * m + stored.rgb * remaining;
    let quantized = floor(clamp(premultiplied, vec3(0.0), vec3(1.0)) * 65535.0 + 0.5) / 65535.0;
    let coverage = f32(to_u16(m + stored.a * remaining)) / 65535.0;
    return vec4(quantized, coverage);
}

// The paint crate's erase commit: values and coverage scale by 1 - m in their 16-bit encoding
fn erased_paint(layer: Operation, stored: vec4<f32>, m: f32) -> vec4<f32> {
    let remaining = 1.0 - m;
    let signed = layer.ids.x == 6u;
    let scaled = stored.rgb * remaining;
    let encode = select(scaled, scaled * 0.5 + 0.5, signed);
    let quantized = floor(clamp(encode, vec3(0.0), vec3(1.0)) * 65535.0 + 0.5) / 65535.0;
    let rgb = select(quantized, quantized * 2.0 - 1.0, signed);
    let coverage = f32(to_u16(stored.a * remaining)) / 65535.0;
    return vec4(rgb, coverage);
}

// live_brush.rs CARRIED_ALPHA: the descriptor names the channel's own stroke alpha
const CARRIED_ALPHA: u32 = 0x10000u;

// A live clone's or smudge's carried values (gpu_composite/live_brush.rs LiveCarried)
@group(0) @binding(20) var carried_scalars: texture_2d_array<u32>;
@group(0) @binding(21) var carried_colors: texture_2d_array<u32>;

// CarriedSlot::descriptor packs color, component, value layer and optional scalar alpha layer into ext.w
fn carried_value(layer: Operation, pixel: vec2<u32>) -> vec4<f32> {
    let at = vec2<i32>(pixel) + bitcast<vec2<i32>>(params.packages[6].xy);
    if any(at < vec2(0)) || any(at >= vec2<i32>(params.source.xy)) {
        return vec4(0.0);
    }

    let descriptor = layer.ext.w;
    let index = i32((descriptor >> 4u) & 0xfffu);
    var raw = vec3(0.0);
    if (descriptor & 2u) != 0u {
        raw = vec3<f32>(textureLoad(carried_colors, at, index, 0).rgb);
    } else {
        raw = vec3(f32(textureLoad(carried_scalars, at, index, 0)[(descriptor >> 2u) & 3u]));
    }

    // A channel with its own stroke alpha (per-channel coverage)
    var alpha = 1.0;
    if (descriptor & CARRIED_ALPHA) != 0u {
        alpha = f32(textureLoad(carried_scalars, at, i32(descriptor >> 17u), 0).x) / 65535.0;
    }

    // Encoded as the paint layers store them (signed: v * 0.5 + 0.5)
    let p = raw / 65535.0;
    return vec4(select(p, p * 2.0 - 1.0, layer.ids.x == 6u), alpha);
}
