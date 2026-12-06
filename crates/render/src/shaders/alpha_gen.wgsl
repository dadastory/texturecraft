// Built-in alpha generators share their CPU oracle's shapes and use noise.wgsl

struct Alpha {
    // kind (the generator's place in SHAPES, 31 for letters), side, seed, item count
    header: vec4<u32>,
    // the generator's settings (LibraryAlpha::gpu_spec)
    values: array<vec4<f32>, 2>,
    // the edge width in stamp units (f32 bits), the band's first row
    band: vec4<u32>,
}

@group(0) @binding(0) var<uniform> alpha: Alpha;
@group(0) @binding(1) var<storage, read> items: array<vec4<f32>>;
@group(0) @binding(2) var level_out: texture_storage_2d<r32float, write>;
@group(0) @binding(3) var level_in: texture_2d<f32>;

const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;

fn value_at(i: u32) -> f32 {
    return alpha.values[i / 4u][i % 4u];
}

// The CPU's smoothstep (brush.rs): a degenerate range still steps
fn step_smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / max(e1 - e0, 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn soft_fill(d: f32, softness: f32) -> f32 {
    return clamp(0.5 - d / (bitcast<f32>(alpha.band.x) * softness), 0.0, 1.0);
}

fn fill(d: f32) -> f32 {
    return soft_fill(d, 1.0);
}

// Distance from p to segment a–b, and the position 0..1 of the closest point along it
fn seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let d = b - a;
    let t = clamp(dot(p - a, d) / max(dot(d, d), 1e-12), 0.0, 1.0);
    return vec2(length(p - a - d * t), t);
}

fn ngon(p: vec2<f32>, n: u32, apothem: f32, phase: f32) -> f32 {
    var most = -3.40282347e38;
    for (var k = 0u; k < n; k++) {
        let t = phase + f32(k) * TAU / f32(n);
        most = max(most, p.x * cos(t) + p.y * sin(t));
    }
    return most - apothem;
}

// pow with the CPU's value at a zero base
fn power(base: f32, exponent: f32) -> f32 {
    return select(pow(base, exponent), 0.0, base <= 0.0);
}

fn star(p: vec2<f32>, k: f32, inner: f32, outer: f32, curve: f32) -> f32 {
    let t = abs(fract(atan2(p.x, p.y) / (TAU / k)) - 0.5) * 2.0;
    return fill(length(p) - (inner + (outer - inner) * power(t, curve)));
}

fn fade(p: vec2<f32>) -> f32 {
    return 1.0 - step_smooth(0.55, 0.97, length(p));
}

fn dome(r: f32, radius: f32, softness: f32) -> f32 {
    let q = r / radius;
    return 0.35 * soft_fill(r - radius, softness) + 0.65 * sqrt(max(1.0 - q * q, 0.0));
}

fn perlin_fbm(p: vec3<f32>, octaves: u32, seed: u32) -> f32 {
    return fbm(p, clamp(octaves, 1u, 12u), seed, true);
}

fn value_fbm(p: vec3<f32>, octaves: u32, seed: u32) -> f32 {
    return fbm(p, clamp(octaves, 1u, 12u), seed, false);
}

// As composite_patterns.wgsl's cellular with details: nearest and second distances and the id
fn cellular_noise(p: vec3<f32>, seed: u32) -> vec3<f32> {
    let cell = vec3<i32>(floor(p));
    let local = fract(p);
    var nearest = 4.0;
    var second = 4.0;
    var feature_id = 0u;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let shift = vec3(x, y, z);
                let bits = hash(cell + shift, seed * 0xc2b2ae35u);
                let delta = vec3<f32>(shift) + vec3<f32>(bits) / 4294967296.0 - local;
                let distance = dot(delta, delta);
                if distance < nearest {
                    second = nearest;
                    nearest = distance;
                    feature_id = bits.x ^ bits.y;
                } else if distance < second {
                    second = distance;
                }
            }
        }
    }
    return vec3(min(sqrt(nearest), 1.0), min(sqrt(second), 1.0), f32(feature_id) / 4294967296.0);
}

fn cell_hash(cell: vec3<i32>, seed: u32) -> f32 {
    return f32(hash(cell, seed * 0x9e3779b9u).x) / 4294967296.0;
}

// Rust's f32::round: halves away from zero
fn round_away(x: f32) -> f32 {
    return sign(x) * floor(abs(x) + 0.5);
}

fn shape(kind: u32, p: vec2<f32>) -> f32 {
    let x = p.x;
    let y = p.y;
    let a = abs(p);
    let r = length(p);
    let seed = alpha.header.z;
    let count = alpha.header.w;
    let v0 = value_at(0u);
    let v1 = value_at(1u);
    let v2 = value_at(2u);
    let v3 = value_at(3u);
    switch kind {
        // Basic
        case 0u: {
            let coverage = max(1.0 - (x * x + y * y), 0.0);
            return select(power(coverage, 2.0 / v0), coverage * coverage, v0 == 1.0);
        }
        case 1u: { return soft_fill(r - 0.95, v0); }
        case 2u: { return soft_fill(max(a.x, a.y) - 0.9, v0); }
        case 3u: { return soft_fill(max(a.x - 0.95, a.y - 0.45), v0); }
        case 4u: { return soft_fill(ngon(vec2(x, y + 0.24), 3u, 0.475, -PI / 2.0), v0); }
        case 5u: { return soft_fill(ngon(p, 6u, 0.82, 0.0), v0); }
        case 6u: { return fill(abs(r - 0.72) - v0); }
        case 7u: { return fill(min(max(a.x - v0, a.y - 0.92), max(a.x - 0.92, a.y - v0))); }
        case 8u: { return star(vec2(x, y + 0.06), 5.0, v0, 0.97, 1.0); }
        case 9u: { return star(p, 4.0, v0, 0.97, 3.0); }
        case 10u: { return star(p, 6.0, v0, 0.95, 1.0); }
        case 11u: { return fill(min(max(max(a.x - v0, y - 0.15), -0.9 - y), ngon(vec2(x, y - 0.35), 3u, 0.25, -PI / 2.0))); }
        case 12u: {
            let center = clamp(floor((p + 0.9) / v1), vec2(0.0), vec2(v0 - 1.0)) * v1 - v3;
            return fill(length(p - center) - v2);
        }

        // Grunge
        case 13u: {
            var m = 0.0;
            for (var i = 0u; i < count; i += 2u) {
                let line = items[i];
                let look = items[i + 1u];
                let hit = seg(p, line.xy, line.zw);
                let t = hit.y * 2.0 - 1.0;
                m = max(m, fill(hit.x - look.x * sqrt(1.0 - t * t)) * look.y);
            }
            return m * fade(p);
        }
        case 14u: {
            let uv = p * v0;
            let w = perlin_fbm(vec3(uv * 3.0, 1.7), u32(v2), seed) - 0.5;
            let cells = cellular_noise(vec3(uv * 3.5 + w * 0.8 * v3, 0.5), seed);
            if cells.z >= 0.45 * v1 { return 0.0; }
            let rough = value_fbm(vec3(uv * 14.0, 2.3), 3u, seed + 1u);
            return fill(0.1 + 0.12 * rough - (cells.y - cells.x)) * fade(p);
        }
        case 15u: {
            let angle = atan2(y, x);
            let edge = 0.36 + 0.3 * (perlin_fbm(vec3(cos(angle) * 1.5 + 4.0, sin(angle) * 1.5, 0.0), 3u, seed) - 0.5) * v0;
            var m = fill(r - edge);
            for (var i = 0u; i < count; i++) {
                let drop = items[i];
                m = max(m, fill(length(p - drop.xy) - drop.z));
            }
            return m;
        }
        case 16u: {
            let uv = p * v0;
            let holes = cellular_noise(vec3(uv * 7.0, 0.3), seed).x;
            let fine = cellular_noise(vec3(uv * 15.0, 1.1), seed + 3u).x;
            let body = fill(r - 0.75 - 0.4 * (perlin_fbm(vec3(uv * 2.0, 0.8), 3u, seed) - 0.5) * v2);
            return clamp((holes - (0.28 - 0.2 * (v1 - 1.0))) * 5.0, 0.0, 1.0) * clamp((fine - (0.2 - 0.15 * (v1 - 1.0))) * 4.0, 0.0, 1.0) * body;
        }
        case 17u: {
            let uv = p * v0;
            let spots = clamp((perlin_fbm(vec3(uv * 2.6, 3.1), u32(v2), seed) - (0.55 - 0.2 * (v1 - 1.0))) * 7.0, 0.0, 1.0);
            let specks = clamp((noise(vec3(uv * 30.0, 0.5), seed, false) - (0.86 - 0.1 * (v1 - 1.0))) * 8.0, 0.0, 0.6);
            return min(spots + specks, 1.0) * fade(p);
        }
        case 18u: {
            let uv = p * v0;
            let w = perlin_fbm(vec3(uv * 2.0, 5.0), 3u, seed) - 0.5;
            let cells = cellular_noise(vec3(uv.x * 2.6 + w, uv.y * 2.6 + w * 0.7, 0.2), seed + 5u);
            let line = 1.0 - step_smooth(0.015 * v1, 0.045 * v1, cells.y - cells.x);
            let interruption = clamp((value_fbm(vec3(uv * 4.0, 7.0), 3u, seed + 2u) - 0.35 * v2) * 4.0, 0.0, 1.0);
            return line * interruption * fade(p);
        }
        case 19u: { return clamp((noise(vec3(p * v0, 0.0), seed, false) - v1) * 10.0, 0.0, 1.0) * fade(p); }

        // Organic
        case 20u: {
            var m = 0.0;
            for (var i = 0u; i < count; i += 4u) {
                let bounds = items[i + 2u];
                if x < bounds.x || y < bounds.y || x > bounds.z || y > bounds.w { continue; }
                var points = array<vec2<f32>, 4>(items[i].xy, items[i].zw, items[i + 1u].xy, items[i + 1u].zw);
                let width = items[i + 3u].x;
                for (var k = 0u; k < 3u; k++) {
                    let hit = seg(p, points[k], points[k + 1u]);
                    m = max(m, fill(hit.x - width * (1.0 - (f32(k) + hit.y) / 3.0)));
                }
            }
            return m;
        }
        case 21u: {
            let u = x * v3 - y * v2;
            let v = x * v2 + y * v3;
            let stem = fill(seg(vec2(u, v), vec2(0.0, -0.97), vec2(0.0, -0.8)).x - 0.015);
            let t = (v + 0.85) / 1.7;
            if !(t >= 0.0 && t <= 1.0) { return stem; }
            let half = 0.38 * power(max(sin(PI * t), 0.0), 0.8) * (1.0 - 0.3 * t);
            let q = (v - abs(u) * 0.8) * v0;
            let vein = max(fill(abs(u) - 0.012 * v1), fill(abs(q - round_away(q)) / v0 - 0.006 * v1));
            return max(fill(abs(u) - half) * (1.0 - 0.45 * vein), stem);
        }
        case 22u: {
            let d = length(vec2(x / 0.55, y)) + (perlin_fbm(vec3(p * 2.5, 9.0), 3u, seed) - 0.5) * 0.25 * v1;
            let rings = 0.5 + 0.5 * cos(d * v0);
            let core = 1.0 - step_smooth(0.12, 0.22, d);
            return max(rings * 0.7, core) * (1.0 - step_smooth(0.7, 0.95, d));
        }

        // Hard surface
        case 23u: { return dome(r, 0.7, v0); }
        case 24u: {
            return max(max(soft_fill(r - 0.95, v1) * 0.4, soft_fill(ngon(p, u32(v0), 0.7, 0.0), v1) * 0.75), soft_fill(r - 0.6, v1));
        }
        case 25u: { return dome(r, 0.9, 1.0) * (1.0 - fill(max(a.y - v0, a.x - 0.7))); }
        case 26u: {
            let cut = min(max(a.y - v0, a.x - 0.5), max(a.x - v0, a.y - 0.5));
            return dome(r, 0.9, 1.0) * (1.0 - fill(cut));
        }
        case 27u: {
            var m = 0.0;
            for (var i = 0u; i < u32(v0); i++) {
                let cx = v3 + f32(i) * v1;
                m = max(m, fill(seg(p, vec2(cx - 0.07, -0.2), vec2(cx + 0.07, 0.2)).x - v2));
            }
            return m;
        }
        case 28u: {
            var m = 0.0;
            for (var i = 0u; i < u32(v0); i++) {
                let cy = v3 + f32(i) * v1;
                m = max(m, fill(seg(p, vec2(-0.7, cy), vec2(0.7, cy)).x - v2));
            }
            return m;
        }
        case 29u: {
            let uv = p * v0;
            let cell = vec2<i32>(floor(uv));
            let over = ((cell.x + cell.y) & 1) == 0;
            let thread = select(sin(PI * fract(uv.x)), sin(PI * fract(uv.y)), over);
            return thread * fill(max(a.x, a.y) - 0.92);
        }
        case 30u: {
            let v = y * v1;
            let row = floor(v);
            let u = x * v0 + select(0.0, 0.5, (i32(row) & 1) == 0);
            let fu = fract(u);
            let fv = fract(v);
            let d = max((abs(fu - 0.5) - (0.47 - 0.03 * (v2 - 1.0))) / v0, (abs(fv - 0.5) - (0.44 - 0.06 * (v2 - 1.0))) / v1);
            let tint = 0.7 + 0.3 * cell_hash(vec3(i32(floor(u)), i32(row), 0), seed);
            return fill(d) * tint * fill(max(a.x, a.y) - 0.92);
        }

        // Stencil letters
        default: {
            var nearest = 3.40282347e38;
            for (var i = 0u; i < count; i++) {
                nearest = min(nearest, seg(p, items[i].xy, items[i].zw).x);
            }
            return fill(nearest - 0.11 * v0);
        }
    }
}

// The finest level: one sample at each texel's centre, as LibraryAlpha::render_configured
@compute @workgroup_size(8, 8)
fn generate(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = alpha.header.y;
    let texel = vec2(id.x, id.y + alpha.band.y);
    if texel.x >= side || texel.y >= side { return; }

    let centre = (vec2<f32>(texel) + 0.5) / f32(side);
    let coverage = shape(alpha.header.x, vec2(centre.x * 2.0 - 1.0, 1.0 - centre.y * 2.0));
    let finite = coverage == coverage && abs(coverage) <= 3.40282347e38;
    textureStore(level_out, vec2<i32>(texel), vec4(select(0.0, clamp(coverage, 0.0, 1.0), finite)));
}

// The next level: the mean of each 2×2 block of the level above, as AlphaImage::new
@compute @workgroup_size(8, 8)
fn downsample(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = textureDimensions(level_out).x;
    if id.x >= side || id.y >= side { return; }

    let at = vec2<i32>(id.xy) * 2;
    let sum = textureLoad(level_in, at, 0).x + textureLoad(level_in, at + vec2(1, 0), 0).x + textureLoad(level_in, at + vec2(0, 1), 0).x
        + textureLoad(level_in, at + vec2(1, 1), 0).x;
    textureStore(level_out, vec2<i32>(id.xy), vec4(sum * 0.25));
}
