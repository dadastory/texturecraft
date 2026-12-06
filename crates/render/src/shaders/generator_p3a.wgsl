// Per-texel generator operations use procedural.x to select the ramp
const GENERATOR_KIND_OPCODE: u32 = 47u;
const P3A_DISTANCE: u32 = 1u;
const P3A_LINEAR_GRADIENT: u32 = 2u;
const P3A_GRAYSCALE: u32 = 3u;

// Smallest squared start-to-end span the gradient divides by (three_d_distance.rs)
const P3A_MIN_GRADIENT_LENGTH_SQUARED: f32 = 1e-12;
const P3A_MISSING_IMAGE: u32 = 0xffffffffu;

// A histogram scan this narrow is a hard step (f32::EPSILON), a balanced range this narrow too (GeneratorGlobal::MIN_RANGE)
const P3A_MIN_SCAN_WIDTH: f32 = 1.1920929e-7;
const P3A_MIN_BALANCED_RANGE: f32 = 1e-6;

// `input` is the replaced input in effects.w, read once by generator_ramp
fn generator_p3a_ramp(effect: Operation, texel: LayerTexel, input: vec3<f32>) -> f32 {
    switch effect.procedural.x {
        case P3A_DISTANCE: {
            let from_point = length(p3a_uniform_position(effect, texel, input) - effect.low.xyz);
            let radius = effect.high.x;
            let gradient = select(0.0, clamp(1.0 - from_point / radius, 0.0, 1.0), radius > 0.0);
            return p3a_histogram_scan(gradient, effect.high.y, effect.high.z);
        }

        case P3A_LINEAR_GRADIENT: {
            let span = effect.high.xyz - effect.low.xyz;
            let length_squared = dot(span, span);
            var along = 0.0;
            if length_squared > P3A_MIN_GRADIENT_LENGTH_SQUARED {
                along = dot(p3a_uniform_position(effect, texel, input) - effect.low.xyz, span) / length_squared;
            }
            return p3a_balanced(clamp(along, 0.0, 1.0), effect.uv.z, effect.uv.w);
        }

        case P3A_GRAYSCALE: {
            return p3a_grayscale(effect, texel, input);
        }

        default: {
            return 0.0;
        }
    }
}

// Normalize all axes by the longest mesh side and centre uncovered texels at 0.5
fn p3a_uniform_position(effect: Operation, texel: LayerTexel, input: vec3<f32>) -> vec3<f32> {
    if effect.effects.w != 0u {
        return input;
    }

    return texel.surface.position * effect.uv.x + 0.5;
}

// The histogram scan: a ramp 1 - contrast wide slid through the values (histogram_scan.rs)
fn p3a_histogram_scan(value: f32, position: f32, contrast: f32) -> f32 {
    if position <= 0.0 {
        return 0.0;
    }

    if position >= 1.0 {
        return 1.0;
    }

    let width = 1.0 - clamp(contrast, 0.0, 1.0);
    let low = (1.0 - position) * (1.0 + width) - width;
    if width <= P3A_MIN_SCAN_WIDTH {
        return select(0.0, 1.0, value >= low);
    }

    return clamp((value - low) / width, 0.0, 1.0);
}

// Balance and contrast like GeneratorGlobal::apply
fn p3a_balanced(value: f32, balance: f32, contrast: f32) -> f32 {
    if balance == 0.5 && contrast == 0.0 {
        return value;
    }

    let clamped = clamp(balance, 0.0, 1.0);
    let low = max(1.0 - 2.0 * clamped, 0.0);
    let high = min(2.0 - 2.0 * clamped, 1.0);
    let middle = (low + high) * 0.5;
    let keep = 1.0 - clamp(contrast, 0.0, 1.0);
    let first = middle - (middle - low) * keep;
    let last = middle + (high - middle) * keep;
    if last - first < P3A_MIN_BALANCED_RANGE {
        return select(0.0, 1.0, value >= middle);
    }

    return clamp((value - first) / (last - first), 0.0, 1.0);
}

// Tile and rotate around the UV centre before the grayscale adjustment
fn p3a_grayscale(effect: Operation, texel: LayerTexel, input: vec3<f32>) -> f32 {
    let centred = udim_mesh_uv(texel.uv) - 0.5;
    let turned = vec2(centred.x * effect.high.x - centred.y * effect.high.y, centred.x * effect.high.y + centred.y * effect.high.x);
    let at = turned * effect.high.z + 0.5;
    var rgb = vec3(0.0);
    if effect.procedural.y != 0u {
        let image = srgb[effect.procedural.y - 1u];
        if image != P3A_MISSING_IMAGE {
            rgb = material_image_at(image, at).rgb;
        }
    } else if effect.effects.w != 0u {
        rgb = input;
    }
    return p3a_balanced(clamp(p3a_gray(u32(effect.high.w), rgb), 0.0, 1.0), effect.uv.z, effect.uv.w);
}

// GeneratorGrayscale::gray, by its index in GeneratorGrayscale::ALL
fn p3a_gray(mode: u32, rgb: vec3<f32>) -> f32 {
    switch mode {
        case 0u: { return (max(max(rgb.r, rgb.g), rgb.b) + min(min(rgb.r, rgb.g), rgb.b)) * 0.5; }
        case 1u: { return rgb.r * 0.299 + rgb.g * 0.587 + rgb.b * 0.114; }
        case 2u: { return (rgb.r + rgb.g + rgb.b) / 3.0; }
        case 3u: { return max(max(rgb.r, rgb.g), rgb.b); }
        case 4u: { return min(min(rgb.r, rgb.g), rgb.b); }
        case 5u: { return rgb.r; }
        case 6u: { return rgb.g; }
        default: { return rgb.b; }
    }
}
