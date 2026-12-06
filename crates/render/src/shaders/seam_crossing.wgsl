// Padding across UV seams: each listed padding texel of a display map takes its source texel's value

@group(0) @binding(0) var<uniform> crossing: Crossing;
@group(0) @binding(1) var source_map: texture_2d<f32>;

// Padding texel and source texel indices
@group(0) @binding(2) var<storage, read> pairs: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read_write> values: array<vec4<f32>>;

// The pairs this update copies, indices into pairs and values
@group(0) @binding(5) var<storage, read> selected: array<u32>;

// Per texel the baked occlusion the Orm map multiplies in and the occlusion channel, as f32 bits (SEAM_OCCLUSION_OUTPUT)
@group(0) @binding(4) var occlusion_map: texture_2d<u32>;

// Read every source before any padding texel is written, as the CPU pads from the composite
@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.y * crossing.row + id.x;
    if index >= crossing.count {
        return;
    }

    let pair = selected[index];
    let source = pairs[pair].y;
    values[pair] = textureLoad(source_map, vec2(source % crossing.width, source / crossing.width), 0);
}

// The Orm map's source texel with its unmultiplied occlusion channel in red
@compute @workgroup_size(64)
fn gather_occlusion(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.y * crossing.row + id.x;
    if index >= crossing.count {
        return;
    }

    let pair = selected[index];
    let source = vec2(pairs[pair].y % crossing.width, pairs[pair].y / crossing.width);
    let orm = textureLoad(source_map, source, 0);
    values[pair] = vec4(bitcast<f32>(textureLoad(occlusion_map, source, 0).y), orm.yzw);
}

@group(0) @binding(6) var<storage, read> pair_slots: array<u32>;
@group(0) @binding(7) var<storage, read> slot_words: array<u32>;
@group(0) @binding(8) var<uniform> exact: Exact;

fn decoded(word: u32) -> vec4<f32> {
    if exact.mode == 2u {
        return vec4(unpack2x16float(slot_words[word]), unpack2x16float(slot_words[word + 1u]));
    }

    let bytes = unpack4x8unorm(slot_words[word]);
    if exact.mode == 1u {
        return bytes;
    }

    // The render target encodes the linear value into the byte the composite wrote
    let low = bytes.rgb / 12.92;
    let high = pow((bytes.rgb + vec3(0.055)) / 1.055, vec3(2.4));
    return vec4(select(high, low, bytes.rgb <= vec3(0.04045)), bytes.a);
}

@compute @workgroup_size(64)
fn gather_exact(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.y * crossing.row + id.x;
    if index >= crossing.count {
        return;
    }

    let pair = selected[index];
    values[pair] = decoded(pair_slots[pair] * exact.words + exact.first_word);
}

// The Orm map's source with its unmultiplied occlusion channel in red
@compute @workgroup_size(64)
fn gather_exact_occlusion(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.y * crossing.row + id.x;
    if index >= crossing.count {
        return;
    }

    let pair = selected[index];
    let slot = pair_slots[pair] * exact.words;
    let orm = decoded(slot + exact.first_word);
    values[pair] = vec4(bitcast<f32>(slot_words[slot + exact.occlusion_word + 1u]), orm.yzw);
}

// One point on the padding texel's centre
@vertex
fn place(@location(0) texel: u32, @location(1) value: vec4<f32>) -> Placed {
    let size = vec2<f32>(vec2(crossing.width, crossing.height));
    let at = (vec2<f32>(vec2(texel % crossing.width, texel / crossing.width)) + 0.5) / size;
    return Placed(vec4(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), value);
}

@fragment
fn fill(placed: Placed) -> @location(0) vec4<f32> {
    return placed.value;
}

// The source's occlusion channel times the padding texel's own bake, as the composite packs the Orm map
@fragment
fn fill_occlusion(placed: Placed) -> @location(0) vec4<f32> {
    let bake = bitcast<f32>(textureLoad(occlusion_map, vec2<u32>(placed.position.xy), 0).x);
    let red = u32(clamp(bake * placed.value.x, 0.0, 1.0) * 255.0 + 0.5);
    return vec4(f32(red) / 255.0, placed.value.yzw);
}
