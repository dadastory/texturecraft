// Measure all chunks before depositing so each stamp reads only earlier stamps

// Stamp state holds bounds, nearest distance and index, deposit flag, shift, lane and 2D center
@group(1) @binding(0) var<storage, read_write> stamp_state: array<atomic<u32>>;
// Per lane: has a previous center, previous center x and y (f32 bits), unused
@group(1) @binding(1) var<storage, read_write> lane_state: array<u32>;

struct Smudge {
    strength: f32,
    // 1 when every symmetry copy drags its own trail (lane textures bound)
    isolated: u32,
    // Carried channels with one component (R16Uint layers) and with three (Rgba16Uint layers)
    scalars: u32,
    colors: u32,
    // u32 words per tile in deposit_out
    tile_words: u32,

    // Per-channel mode appends source coverage and independent stroke and lane alphas in scalar-first order
    channel_alphas: u32,

    // Clone stamps read the offset source even after the stroke has deposited paint
    clone_mode: u32,
    // Scalars keep the Rust layout (a vec2 would align to 8 bytes)
    clone_x: i32,
    clone_y: i32,
}
@group(1) @binding(2) var<uniform> smudge: Smudge;
@group(1) @binding(3) var lane_alpha: texture_2d<u32>;
// Four scalar channels per layer (RGBA16), as the compositor writes pickup sources
@group(1) @binding(4) var source_scalars: texture_2d_array<u32>;
@group(1) @binding(5) var source_colors: texture_2d_array<u32>;
@group(1) @binding(6) var carried_scalars: texture_2d_array<u32>;
@group(1) @binding(7) var carried_colors: texture_2d_array<u32>;
@group(1) @binding(8) var lane_scalars: texture_2d_array<u32>;
@group(1) @binding(9) var lane_colors: texture_2d_array<u32>;

// Readback pairs stroke and lane values after their alpha planes, with optional per-channel alpha pairs last
@group(1) @binding(10) var<storage, read_write> deposit_out: array<u32>;

const STATE_MIN_X: u32 = 0u;
const STATE_MAX_X: u32 = 2u;
const STATE_DISTANCE: u32 = 4u;
const STATE_CENTER: u32 = 5u;
const STATE_ACTIVE: u32 = 6u;
const STATE_SHIFT: u32 = 7u;
const STATE_LANE: u32 = 9u;
const STATE_UV_CENTER: u32 = 10u;
const NO_DISTANCE: f32 = 3.402823466e38;
// Lower bound when normalizing a nearly transparent pickup (MIN_BLEND_WEIGHT)
const MIN_BLEND_WEIGHT: f32 = 1e-6;

// Break distance ties in row-major order using the CPU raster's squared-texel tolerance
const CENTER_TIE: f32 = 0.0625;

// A triangle's tie allowance in squared world units: CENTER_TIE times its world area per texel
fn center_tie(triangle: u32) -> f32 {
    let v = triangle * 3u;
    let a = vertices[v];
    let b = vertices[v + 1u];
    let c = vertices[v + 2u];
    let size = vec2<f32>(params.surface_size);
    let uv_area = abs(edge(vec2(a.position.w, a.normal.w), vec2(b.position.w, b.normal.w), vec2(c.position.w, c.normal.w))) * size.x * size.y;
    if !(uv_area > 0.0) { return 0.0; }
    let world_area = length(cross(b.position.xyz - a.position.xyz, c.position.xyz - a.position.xyz)) * params.mesh.w * params.mesh.w;
    return CENTER_TIE * world_area / uv_area;
}

// Use full-precision barycentrics so large triangles pick the same center as the CPU
fn owner_point(pixel: vec2<u32>, hit: vec2<u32>) -> vec3<f32> {
    let v = hit.x * 3u;
    let a = vertices[v];
    let b = vertices[v + 1u];
    let c = vertices[v + 2u];
    let size = vec2<f32>(params.surface_size);
    let uv_a = vec2(a.position.w, a.normal.w) * size;
    let uv_b = vec2(b.position.w, b.normal.w) * size;
    let uv_c = vec2(c.position.w, c.normal.w) * size;
    let area = edge(uv_a, uv_b, uv_c);
    let xy = unpack2x16unorm(hit.y);
    var weights = vec3(max(0.0, 1.0 - xy.x - xy.y), xy);
    if abs(area) >= 1e-12 {
        let center = vec2<f32>(pixel) + 0.5;
        let full = vec2(edge(uv_c, uv_a, center), edge(uv_a, uv_b, center)) * (1.0 / area);
        weights = vec3(1.0 - full.x - full.y, full);
    }
    return (a.position.xyz * weights.x + b.position.xyz * weights.y + c.position.xyz * weights.z) * params.mesh.w + params.mesh.xyz;
}

// The squared distance from the dab center of a surface point inside the dab's volume
fn volume_distance(dab: Dab, point: vec3<f32>) -> f32 {
    let offset = point - dab.center.xyz;
    let local = vec2(dot(offset, dab.tangent.xyz), dot(offset, dab.bitangent.xyz)) / dab.center.w;
    if dot(local, local) > 2.0 || abs(dot(offset, dab.normal.xyz)) > dab.center.w * dab.normal.w {
        return NO_DISTANCE;
    }

    return dot(offset, offset);
}

// Check every surface sharing this texel against its own triangle's distance tolerance
fn texel_distance(dab: Dab, pixel: vec2<u32>, hit: vec2<u32>) -> vec2<f32> {
    var nearest = volume_distance(dab, owner_point(pixel, hit));
    var reach = NO_DISTANCE;
    if nearest < NO_DISTANCE { reach = nearest - center_tie(hit.x); }
    if shared_surfaces {
        let first = textureLoad(cover_first, vec2<i32>(pixel), 0).x;
        if first != 0u {
            var entry = first - 1u;
            loop {
                let triangle = covers[entry * 3u];
                let second = bitcast<f32>(covers[entry * 3u + 1u]);
                let third = bitcast<f32>(covers[entry * 3u + 2u]);
                let surface = triangle & ~LAST_COVER;
                let distance = volume_distance(dab, texel_surface(surface, vec3(1.0 - second - third, second, third)).point);
                if distance < NO_DISTANCE {
                    nearest = min(nearest, distance);
                    reach = min(reach, distance - center_tie(surface));
                }
                if (triangle & LAST_COVER) != 0u { break; }
                entry++;
            }
        }
    }
    return vec2(nearest, reach);
}

// Measure opacity before Quick Mask and retain the adjusted distance for center selection
fn smudge_texel(pixel: vec2<u32>, first: u32) -> vec2<f32> {
    let hit = brush_surface_hit(pixel);
    if hit.x == NONE { return vec2(0.0, NO_DISTANCE); }
    let dab = dabs[tiles[first]];
    var opacity = 0.0;
    var reach = NO_DISTANCE;
    if params.flags.x != 0u {
        opacity = uv_opacity(dab, pixel);
    } else {
        let distance = texel_distance(dab, pixel, hit);
        reach = distance.y;
        if distance.x < NO_DISTANCE {
            atomicMin(&stamp_state[STATE_DISTANCE], bitcast<u32>(distance.x));
        }
        let owner = owner_surface(pixel, hit);
        var tested = false;
        var hidden = false;
        opacity = world_opacity(dab, owner, 1.0, &tested, &hidden);
        if shared_surfaces {
            let first_cover = textureLoad(cover_first, vec2<i32>(pixel), 0).x;
            if first_cover != 0u {
                opacity = max(opacity, cover_opacity(dab, first_cover, 1.0));
            }
        }
    }
    if opacity > 0.0 {
        atomicMin(&stamp_state[STATE_MIN_X], pixel.x);
        atomicMin(&stamp_state[STATE_MIN_X + 1u], pixel.y);
        atomicMax(&stamp_state[STATE_MAX_X], pixel.x);
        atomicMax(&stamp_state[STATE_MAX_X + 1u], pixel.y);
    }
    return vec2(max(opacity, 0.0), reach);
}

// Each scratch tile holds opacity and a separate distance plane for center selection
@compute @workgroup_size(8, 8)
fn smudge_measure(@builtin(global_invocation_id) id: vec3<u32>) {
    let header = id.z * 6u;
    let origin = vec2(tiles[header], tiles[header + 1u]) + vec2(id.x * 2u, id.y);
    let first = tiles[header + 2u];
    let local = id.y * 64u + id.x * 2u;
    let distances = tiles[header + 5u] + local;
    let a = smudge_texel(origin, first);
    let b = smudge_texel(origin + vec2(1u, 0u), first);
    alpha_out[id.z * 4096u + local] = bitcast<u32>(a.x);
    alpha_out[id.z * 4096u + local + 1u] = bitcast<u32>(b.x);
    alpha_out[distances] = bitcast<u32>(a.y);
    alpha_out[distances + 1u] = bitcast<u32>(b.y);
}

// The first texel (row-major) tied with the nearest distance, the CPU raster's stamp center
@compute @workgroup_size(8, 8)
fn smudge_center(@builtin(global_invocation_id) id: vec3<u32>) {
    let header = id.z * 6u;
    let nearest = atomicLoad(&stamp_state[STATE_DISTANCE]);
    let width = params.surface_size.x;
    let distances = tiles[header + 5u] + id.y * 64u + id.x * 2u;
    for (var k = 0u; k < 2u; k++) {
        let pixel = vec2(tiles[header], tiles[header + 1u]) + vec2(id.x * 2u + k, id.y);
        if nearest != bitcast<u32>(NO_DISTANCE) && bitcast<f32>(alpha_out[distances + k]) <= bitcast<f32>(nearest) {
            atomicMin(&stamp_state[STATE_CENTER], pixel.y * width + pixel.x);
        }
    }
}

// Compare the fraction directly to match Rust's half-away-from-zero rounding near a half
fn round_away(v: f32) -> f32 {
    let whole = floor(abs(v));
    return sign(v) * (whole + select(0.0, 1.0, abs(v) - whole >= 0.5));
}

@compute @workgroup_size(1)
fn smudge_resolve() {
    let low = vec2(atomicLoad(&stamp_state[STATE_MIN_X]), atomicLoad(&stamp_state[STATE_MIN_X + 1u]));
    let high = vec2(atomicLoad(&stamp_state[STATE_MAX_X]), atomicLoad(&stamp_state[STATE_MAX_X + 1u]));
    atomicStore(&stamp_state[STATE_ACTIVE], 0u);

    // A stamp with no texels changes nothing, not even the previous center
    if any(high < low) { return; }

    // A clone reads at its fixed offset from the first stamp on
    if smudge.clone_mode != 0u {
        atomicStore(&stamp_state[STATE_SHIFT], bitcast<u32>(smudge.clone_x));
        atomicStore(&stamp_state[STATE_SHIFT + 1u], bitcast<u32>(smudge.clone_y));
        atomicStore(&stamp_state[STATE_ACTIVE], 1u);
        return;
    }
    var center = vec2(bitcast<f32>(atomicLoad(&stamp_state[STATE_UV_CENTER])), bitcast<f32>(atomicLoad(&stamp_state[STATE_UV_CENTER + 1u])));
    if params.flags.x == 0u {
        let width = params.surface_size.x;
        let index = atomicLoad(&stamp_state[STATE_CENTER]);

        // Texels but no center cannot happen (opacity needs the volume); drag nothing, keep the trail
        if index == 0xffffffffu { return; }
        center = vec2(f32(index % width), f32(index / width)) + 0.5;
    }
    let lane = atomicLoad(&stamp_state[STATE_LANE]) * 4u;
    let had_previous = lane_state[lane] != 0u;
    let previous = vec2(bitcast<f32>(lane_state[lane + 1u]), bitcast<f32>(lane_state[lane + 2u]));
    lane_state[lane] = 1u;
    lane_state[lane + 1u] = bitcast<u32>(center.x);
    lane_state[lane + 2u] = bitcast<u32>(center.y);

    // The first stamp only picks up; a jump across a seam or a lifted cursor drags nothing
    if !had_previous { return; }
    let moved = center - previous;
    let extent = f32(max(high.x - low.x, high.y - low.y)) + 1.0;
    if length(moved) > extent { return; }
    atomicStore(&stamp_state[STATE_SHIFT], bitcast<u32>(i32(-round_away(moved.x))));
    atomicStore(&stamp_state[STATE_SHIFT + 1u], bitcast<u32>(i32(-round_away(moved.y))));
    atomicStore(&stamp_state[STATE_ACTIVE], 1u);
}

fn unit16(v: u32) -> f32 {
    return f32(v) / 65535.0;
}

fn quantize(v: f32) -> u32 {
    return u32(clamp(v, 0.0, 1.0) * 65535.0 + 0.5);
}

// StampBlending::weights: the previous coverage's and the stamp's share
fn blend_weights(previous: f32, stamp: f32) -> vec2<f32> {
    switch params.stamp_blending {
        case BLEND_LIGHTEN: {
            if stamp > previous { return vec2(0.0, stamp); }
            return vec2(previous, 0.0);
        }
        case BLEND_ADD: { return vec2(previous, stamp); }
        default: { return vec2(previous * (1.0 - stamp), stamp); }
    }
}

// An isolated lane reads its own deposited coverage at the source texel
struct Deposit {
    deposits: bool,
    source: vec2<i32>,
    stamp: f32,
    seen: f32,
}

fn deposit_at(pixel: vec2<u32>, opacity: f32, mask: u32) -> Deposit {
    var result = Deposit(false, vec2(0), 0.0, 0.0);
    if atomicLoad(&stamp_state[STATE_ACTIVE]) == 0u { return result; }
    let shift = vec2(bitcast<i32>(atomicLoad(&stamp_state[STATE_SHIFT])), bitcast<i32>(atomicLoad(&stamp_state[STATE_SHIFT + 1u])));
    let source = vec2<i32>(pixel) + shift;
    let a = opacity * quick_limit(pixel, mask);
    if !(a > 0.0) || any(source < vec2(0)) || any(source >= vec2<i32>(params.surface_size)) { return result; }
    if brush_surface_hit(vec2<u32>(source)).x == NONE { return result; }
    let stamp = a * smudge.strength;
    if stamp <= 0.0 { return result; }
    result.deposits = true;
    result.source = source;
    result.stamp = stamp;

    // A clone reads the source only
    if smudge.clone_mode != 0u { return result; }
    if smudge.isolated != 0u {
        result.seen = unit16(textureLoad(lane_alpha, source, 0).x);
    } else {
        result.seen = unit16(textureLoad(alpha_in, source, 0).x);
    }
    return result;
}

fn channel_count() -> u32 {
    return smudge.scalars + smudge.colors;
}

// A channel's own alpha (per-channel alphas) at `at`: the stroke's or the lane's
fn own_alpha(at: vec2<i32>, k: u32, lane: bool) -> f32 {
    if lane { return unit16(textureLoad(lane_scalars, at, smudge.scalars + k, 0).x); }
    return unit16(textureLoad(carried_scalars, at, smudge.scalars + k, 0).x);
}

// A channel's own alpha, 0 without per-channel alphas (the maps then hold no such layers)
fn own_or_zero(at: vec2<i32>, k: u32, lane: bool) -> f32 {
    if smudge.channel_alphas == 0u { return 0.0; }
    return own_alpha(at, k, lane);
}

// Read per-channel coverage from the isolated lane when one is active
fn channel_seen(d: Deposit, k: u32) -> f32 {
    if smudge.channel_alphas == 0u || smudge.clone_mode != 0u { return d.seen; }
    return own_alpha(d.source, k, smudge.isolated != 0u);
}

// The source's coverage of channel `k` (1 without per-channel coverage)
fn source_coverage(source: vec2<i32>, k: u32) -> f32 {
    if smudge.channel_alphas == 0u { return 1.0; }
    let layer = (smudge.scalars + 3u) / 4u + k / 4u;
    return unit16(textureLoad(source_scalars, source, layer, 0)[k % 4u]);
}

// Weight each channel by its deposits over the source coverage, matching Pickup::stamp
fn channel_stamp(d: Deposit, k: u32) -> f32 {
    let seen = channel_seen(d, k);
    return d.stamp * (seen + source_coverage(d.source, k) * (1.0 - seen));
}

// What a texel reads: the carried value seen over the source by its coverage
fn picked(base: vec4<u32>, carried: vec4<u32>, seen: f32, coverage: f32) -> vec4<f32> {
    let b = vec4<f32>(base) / 65535.0;
    if seen <= 0.0 { return b; }
    let source_weight = coverage * (1.0 - seen);
    return (vec4<f32>(carried) / 65535.0 * seen + b * source_weight) / (seen + source_weight);
}

fn blended(value: vec4<f32>, destination: vec4<u32>, weights: vec2<f32>) -> vec4<u32> {
    let total = max(weights.x + weights.y, MIN_BLEND_WEIGHT);
    let mixed = (value * weights.y + vec4<f32>(destination) / 65535.0 * weights.x) / total;
    return vec4(quantize(mixed.x), quantize(mixed.y), quantize(mixed.z), quantize(mixed.w));
}

// Keep the previous value when this channel contributes no alpha
fn deposited(value: vec4<f32>, old: vec4<u32>, stroke_weights: vec2<f32>, alpha: f32, stamp: f32) -> vec4<u32> {
    if smudge.channel_alphas == 0u { return blended(value, old, stroke_weights); }
    let weights = blend_weights(alpha, stamp);
    if weights.y <= 0.0 { return old; }
    return blended(value, old, weights);
}

fn put_scalar(base: u32, pixel: vec2<u32>, value: u32) {
    let local = pixel % 64u;
    let word = base + local.y * 64u + local.x / 2u;
    let shift = (local.x % 2u) * 16u;
    deposit_out[word] = (deposit_out[word] & ~(0xffffu << shift)) | (value << shift);
}

fn put_color(base: u32, pixel: vec2<u32>, value: vec4<u32>) {
    let local = pixel % 64u;
    let word = base + local.y * 128u + local.x * 2u;
    deposit_out[word] = value.x | (value.y << 16u);
    deposit_out[word + 1u] = value.z | (value.w << 16u);
}

fn deposit_texel(pixel: vec2<u32>, opacity: f32, mask: u32, tile: u32) {
    let at = vec2<i32>(pixel);
    let d = deposit_at(pixel, opacity, mask);
    let isolated = smudge.isolated != 0u;
    let own = smudge.channel_alphas != 0u;

    // The texel takes the strongest channel's share (every channel's without per-channel alphas)
    var strongest = d.stamp;
    if own && d.deposits {
        strongest = 0.0;
        for (var k = 0u; k < channel_count(); k++) {
            strongest = max(strongest, channel_stamp(d, k));
        }
    }
    let deposits = d.deposits && strongest > 0.0;
    var base = tile * smudge.tile_words;
    let old_alpha = textureLoad(alpha_in, at, 0).x;
    let stroke = blend_weights(unit16(old_alpha), strongest);
    put_scalar(base, pixel, select(old_alpha, quantize(stroke.x + stroke.y), deposits));
    base += 4096u;
    var lane = vec2(0.0);
    if isolated {
        // With per-channel alphas a lane has no shared alpha (Pickup's lanes)
        let old_lane = textureLoad(lane_alpha, at, 0).x;
        lane = blend_weights(unit16(old_lane), strongest);
        put_scalar(base, pixel, select(old_lane, quantize(lane.x + lane.y), deposits && !own));
        base += 4096u;
    }
    for (var c = 0u; c < smudge.scalars; c++) {
        let stroke_old = vec4(textureLoad(carried_scalars, at, c, 0).x, 0u, 0u, 0u);
        var stroke_new = stroke_old;
        var lane_old = vec4(0u);
        if isolated { lane_old = vec4(textureLoad(lane_scalars, at, c, 0).x, 0u, 0u, 0u); }
        var lane_new = lane_old;
        if deposits {
            let base_value = vec4(textureLoad(source_scalars, d.source, c / 4u, 0)[c % 4u], 0u, 0u, 0u);
            var seen_value = vec4(textureLoad(carried_scalars, d.source, c, 0).x, 0u, 0u, 0u);
            if isolated { seen_value = vec4(textureLoad(lane_scalars, d.source, c, 0).x, 0u, 0u, 0u); }
            let value = picked(base_value, seen_value, channel_seen(d, c), source_coverage(d.source, c));
            let share = channel_stamp(d, c);
            stroke_new = deposited(value, stroke_old, stroke, own_or_zero(at, c, false), share);
            if isolated { lane_new = deposited(value, lane_old, lane, own_or_zero(at, c, true), share); }
        }
        put_scalar(base, pixel, stroke_new.x);
        base += 4096u;
        if isolated {
            put_scalar(base, pixel, lane_new.x);
            base += 4096u;
        }
    }
    for (var c = 0u; c < smudge.colors; c++) {
        let k = smudge.scalars + c;
        let stroke_old = textureLoad(carried_colors, at, c, 0);
        var stroke_new = stroke_old;
        var lane_old = vec4(0u);
        if isolated { lane_old = textureLoad(lane_colors, at, c, 0); }
        var lane_new = lane_old;
        if deposits {
            var seen_value = textureLoad(carried_colors, d.source, c, 0);
            if isolated { seen_value = textureLoad(lane_colors, d.source, c, 0); }
            let value = picked(textureLoad(source_colors, d.source, c, 0), seen_value, channel_seen(d, k), source_coverage(d.source, k));
            let share = channel_stamp(d, k);
            stroke_new = deposited(value, stroke_old, stroke, own_or_zero(at, k, false), share);
            if isolated { lane_new = deposited(value, lane_old, lane, own_or_zero(at, k, true), share); }
        }
        put_color(base, pixel, stroke_new);
        base += 8192u;
        if isolated {
            put_color(base, pixel, lane_new);
            base += 8192u;
        }
    }

    // Each channel's own alpha grows by its share of the stamp
    if !own { return; }
    for (var k = 0u; k < channel_count(); k++) {
        let share = select(0.0, channel_stamp(d, k), deposits);
        let stroke_alpha = own_alpha(at, k, false);
        let stroke_weights = blend_weights(stroke_alpha, share);
        put_scalar(base, pixel, select(quantize(stroke_alpha), quantize(stroke_weights.x + stroke_weights.y), share > 0.0 && stroke_weights.y > 0.0));
        base += 4096u;
        if isolated {
            let lane_alpha_k = own_alpha(at, k, true);
            let lane_weights = blend_weights(lane_alpha_k, share);
            put_scalar(base, pixel, select(quantize(lane_alpha_k), quantize(lane_weights.x + lane_weights.y), share > 0.0 && lane_weights.y > 0.0));
            base += 4096u;
        }
    }
}

@compute @workgroup_size(8, 8)
fn smudge_deposit(@builtin(global_invocation_id) id: vec3<u32>) {
    let header = id.z * 6u;
    let origin = vec2(tiles[header], tiles[header + 1u]) + vec2(id.x * 2u, id.y);
    let mask = tiles[header + 4u];
    let local = id.z * 4096u + id.y * 64u + id.x * 2u;
    deposit_texel(origin, bitcast<f32>(alpha_out[local]), mask, id.z);
    deposit_texel(origin + vec2(1u, 0u), bitcast<f32>(alpha_out[local + 1u]), mask, id.z);
}
