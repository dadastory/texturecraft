struct PageParams {
    // Classification and packing use batch extent, columns and page side
    // Restore uses the cached page extent and header word
    page: vec4<u32>,
    // Classification layout uses the two 8-bit plane masks and a word offset to the payload
    // Restore uses this for the page-local copy origin and extent
    rect: vec4<u32>,
    // Destination word offset, row pitch, and words per plane in compositor scratch
    scratch: vec4<u32>,
}

@group(0) @binding(0) var<uniform> params: PageParams;
@group(0) @binding(1) var raw_page: texture_2d_array<u32>;
@group(0) @binding(2) var<storage, read_write> bounds: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read_write> packed: array<u32>;
@group(0) @binding(4) var<storage, read> cached: array<u32>;
@group(0) @binding(5) var<storage, read_write> scratch: array<u32>;
@group(0) @binding(6) var<storage, read_write> payload_cursor: atomic<u32>;

// Each plane's two header words hold the encoding followed by a constant value or a data offset
const CONSTANT: u32 = 0u;
const UNORM8: u32 = 1u;
const UNORM16: u32 = 2u;
const SNORM16: u32 = 3u;
const HALF: u32 = 4u;
const BFLOAT16: u32 = 5u;

fn page_rect(index: u32) -> vec4<u32> {
    let origin = vec2<u32>(index % params.page.z, index / params.page.z) * params.page.w;
    return vec4<u32>(origin, min(params.page.xy - origin, vec2<u32>(params.page.w)));
}

fn raw_value(texel: u32, plane: u32, rect: vec4<u32>) -> u32 {
    let pixel = rect.xy + vec2<u32>(texel % rect.z, texel / rect.z);
    return textureLoad(raw_page, vec2<i32>(pixel), i32(plane), 0).x;
}

// The unsigned sort order preserves distinct signed zeros and non-finite bit patterns
// Equal extrema identify a bit-exact constant
fn sort_key(bits: u32) -> u32 {
    return select(bits ^ 0x80000000u, ~bits, (bits & 0x80000000u) != 0u);
}

fn unsort_key(key: u32) -> u32 {
    return select(~key, key ^ 0x80000000u, (key & 0x80000000u) != 0u);
}

var<workgroup> lows: array<u32, 64>;
var<workgroup> highs: array<u32, 64>;

@compute @workgroup_size(64)
fn classify_page(
    @builtin(local_invocation_index) lane: u32,
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
) {
    let rect = page_rect(group.z);
    let area = rect.z * rect.w;
    var low = 0xffffffffu;
    var high = 0u;
    for (var texel = group.x * 64u + lane; texel < area; texel += groups.x * 64u) {
        let value = sort_key(raw_value(texel, group.y, rect));
        low = min(low, value);
        high = max(high, value);
    }

    lows[lane] = low;
    highs[lane] = high;
    workgroupBarrier();
    for (var stride = 32u; stride != 0u; stride /= 2u) {
        if lane < stride {
            lows[lane] = min(lows[lane], lows[lane + stride]);
            highs[lane] = max(highs[lane], highs[lane + stride]);
        }
        workgroupBarrier();
    }
    if lane == 0u {
        let plane = group.z * groups.y + group.y;
        bounds[plane * groups.x + group.x] = vec2<u32>(lows[0], highs[0]);
    }
}

// Assign formats and offsets on the GPU after classification and before packing
@compute @workgroup_size(64)
fn layout_pages(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let rows = (params.page.y + params.page.w - 1u) / params.page.w;
    if id.x >= params.page.z * rows { return; }
    let plane = id.x * groups.y + id.y;
    let header = plane * 2u;
    let first = plane * 4u;
    var low_key = 0xffffffffu;
    var high_key = 0u;
    for (var range = 0u; range < 4u; range++) {
        low_key = min(low_key, bounds[first + range].x);
        high_key = max(high_key, bounds[first + range].y);
    }

    let low_bits = unsort_key(low_key);
    if low_key == high_key {
        packed[header] = CONSTANT;
        packed[header + 1u] = low_bits;
        return;
    }

    let low = bitcast<f32>(low_bits);
    let high = bitcast<f32>(unsort_key(high_key));
    var encoding = BFLOAT16;
    if low >= 0.0 && high <= 1.0 {
        let allow_8_bits = (params.rect[id.y / 32u] & (1u << (id.y % 32u))) != 0u;
        encoding = select(UNORM16, UNORM8, allow_8_bits);
    } else if low >= -1.0 && high <= 1.0 {
        encoding = SNORM16;
    } else if low >= -65504.0 && high <= 65504.0 {
        encoding = HALF;
    }
    let rect = page_rect(id.x);
    let samples_per_word = select(2u, 4u, encoding == UNORM8);
    let count = (rect.z * rect.w + samples_per_word - 1u) / samples_per_word;
    packed[header] = encoding;
    packed[header + 1u] = params.rect.z + atomicAdd(&payload_cursor, count);
}

fn encode_bfloat(bits: u32) -> u32 {
    let upper = bits >> 16u;
    let magnitude = bits & 0x7fffffffu;
    if magnitude > 0x7f800000u {
        // Keep NaNs, including ones whose payload does not reach the upper 16 bits
        return upper | 0x40u;
    }

    if magnitude == 0x7f800000u {
        return upper;
    }

    let rounded = (bits + 0x7fffu + (upper & 1u)) >> 16u;
    if (rounded & 0x7fffu) == 0x7f80u {
        // Rounding values just below the f32 limit should keep them finite
        return (rounded & 0x8000u) | 0x7f7fu;
    }

    return rounded;
}

fn pack_sample(bits: u32, encoding: u32) -> u32 {
    let value = bitcast<f32>(bits);
    switch encoding {
        case UNORM8: { return u32(round(value * 255.0)); }
        case UNORM16: { return u32(round(value * 65535.0)); }
        case SNORM16: { return pack2x16snorm(vec2<f32>(value, 0.0)) & 0xffffu; }
        case HALF: { return pack2x16float(vec2<f32>(value, 0.0)) & 0xffffu; }
        default: { return encode_bfloat(bits); }
    }
}

@compute @workgroup_size(64)
fn pack_page(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let header = (id.z * groups.y + id.y) * 2u;
    let encoding = packed[header];
    if encoding == CONSTANT { return; }

    let samples_per_word = select(2u, 4u, encoding == UNORM8);
    let bits_per_sample = 32u / samples_per_word;
    let start = id.x * samples_per_word;
    let rect = page_rect(id.z);
    let area = rect.z * rect.w;
    if start >= area { return; }

    var word = 0u;
    for (var sample = 0u; sample < samples_per_word && start + sample < area; sample++) {
        word |= pack_sample(raw_value(start + sample, id.y, rect), encoding) << (sample * bits_per_sample);
    }
    packed[packed[header + 1u] + id.x] = word;
}

fn unpack_sample(header: u32, texel: u32) -> u32 {
    let encoding = cached[header];
    let offset = cached[header + 1u];
    if encoding == CONSTANT { return offset; }

    let samples_per_word = select(2u, 4u, encoding == UNORM8);
    let bits_per_sample = 32u / samples_per_word;
    let mask = select(0xffffu, 0xffu, encoding == UNORM8);
    let sample = (cached[offset + texel / samples_per_word] >> ((texel % samples_per_word) * bits_per_sample)) & mask;
    switch encoding {
        case UNORM8: { return bitcast<u32>(f32(sample) / 255.0); }
        case UNORM16: { return bitcast<u32>(f32(sample) / 65535.0); }
        case SNORM16: { return bitcast<u32>(unpack2x16snorm(sample).x); }
        case HALF: { return bitcast<u32>(unpack2x16float(sample).x); }
        default: { return sample << 16u; }
    }
}

@compute @workgroup_size(8, 8)
fn restore_page(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.rect.zw) { return; }
    let source = params.rect.xy + id.xy;
    let header = params.page.z + (source.x / params.page.x) * params.page.w + id.z * 2u;
    let texel = source.y * params.page.x + source.x % params.page.x;
    let word = params.scratch.x + id.z * params.scratch.z + id.y * params.scratch.y + id.x;
    scratch[word] = unpack_sample(header, texel);
}
