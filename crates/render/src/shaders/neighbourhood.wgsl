// Keep material alpha separate from geometric UV coverage
struct Params {
    rect: vec4<u32>,       // Absolute origin and extent in source texels.
    buffers: vec4<u32>,    // Original, input, output word offsets, and vertical flag.
    mode: vec4<u32>,       // Radius, filter kind, seed, and first box pass.
    weights: vec4<f32>,    // Opacity, amount, noise frequency, and high-pass middle.
    direction: vec4<f32>,
    // The field stride includes optional input words
    field_layout: vec4<u32>,
    extra: array<vec4<f32>, 2>, // The packages' parameters (NeighbourhoodFilter::extra).
    // The apply origin selects the first row of this dispatch
    stage: vec4<u32>,
    // Clamp nonwrapping stages to the bounds of their own periodic copy
    bounds: vec4<i32>,
}

struct Texel {
    value: vec4<f32>,      // Premultiplied RGB and material alpha.
    coverage: f32,       // Geometric UV coverage, or the blurred weight between box passes.
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> fields: array<u32>;

const MIN_WEIGHT: f32 = 1e-6;
const FIX: f32 = 16777216.0;
const EMPTY: Texel = Texel(vec4(0.0), 0.0);

fn word_at(offset: u32, position: vec2<u32>) -> u32 {
    return offset + (position.y * params.rect.z + position.x) * params.field_layout.x;
}

// An absent sixth word supplies zero input
fn input_at(position: vec2<u32>) -> f32 {
    if params.field_layout.y == 0u { return 0.0; }
    return bitcast<f32>(fields[word_at(params.buffers.x, position) + 5u]);
}

// The stage can lack an input even when the shared fields have input words
fn stage_linked() -> bool {
    return (params.field_layout.y & 2u) != 0u;
}

// Whether this stage has a second input (NeighbourhoodRegion::input bit 3, FilterStage::input2)
fn stage_has_second_input() -> bool {
    return (params.field_layout.y & 8u) != 0u;
}

// The stage's second input's colour at an original-field texel (words 8..11), zero without one
fn input2_color_at(position: vec2<u32>) -> vec3<f32> {
    if !stage_has_second_input() { return vec3(0.0); }
    let i = word_at(params.buffers.x, position);
    return bitcast<vec3<f32>>(vec3(fields[i + 8u], fields[i + 9u], fields[i + 10u]));
}

// Use color input words when present and replicate gray otherwise
fn input_color_at(position: vec2<u32>) -> vec3<f32> {
    if (params.field_layout.y & 4u) == 0u { return vec3(input_at(position)); }
    let i = word_at(params.buffers.x, position);
    return bitcast<vec3<f32>>(vec3(fields[i + 5u], fields[i + 6u], fields[i + 7u]));
}

// What the stage filters (NeighbourhoodFilter::context): a mask, or content by channel kind
const STAGE_MASK: u32 = 0u;
const STAGE_COLOR: u32 = 1u;
const STAGE_SCALAR: u32 = 2u;
const STAGE_SIGNED: u32 = 3u;
const STAGE_NORMAL_MAP: u32 = 4u;

fn stage_context() -> u32 {
    return params.stage.x;
}

fn stage_wraps() -> bool {
    return (params.stage.y & 1u) != 0u;
}

// Which copy of the set a field-local texel lies in, per axis: -1 before, 0 in, 1 past the set
fn copy_of(point: vec2<i32>) -> vec2<i32> {
    return select(select(vec2(0), vec2(1), point >= params.bounds.zw), vec2(-1), point < params.bounds.xy);
}

// Count whole periods on each axis even when the halo spans multiple copies
fn periodic_copy(point: vec2<i32>) -> vec2<i32> {
    let period = max(params.bounds.zw - params.bounds.xy, vec2(1));
    let offset = point - params.bounds.xy;
    let truncated = offset / period;
    return truncated - select(vec2(0), vec2(1), (offset < vec2(0)) & (truncated * period != offset));
}

// Nonwrapping stages can read only the clipped bounds of this copy
fn copy_segment(point: vec2<i32>) -> vec4<i32> {
    let size = vec2<i32>(params.rect.zw);
    if stage_wraps() {
        return vec4(vec2(0), size);
    }

    let copy = copy_of(point);
    let start = select(select(params.bounds.xy, params.bounds.zw, copy > vec2(0)), vec2(0), copy < vec2(0));
    let end = select(select(params.bounds.zw, size, copy > vec2(0)), params.bounds.xy, copy < vec2(0));
    return vec4(clamp(start, vec2(0), size), clamp(end, vec2(0), size));
}

// The copy of the set the texel being written lies in (apply_neighbourhood)
var<private> output_copy: vec2<i32> = vec2(0);

// Decode the origin as signed because a wrapping halo can extend below zero
fn field_origin() -> vec2<i32> {
    return bitcast<vec2<i32>>(params.rect.xy);
}

// Keep the box-pass classification in sync with NeighbourhoodFilter::uses_box
fn uses_box_kind(kind: u32) -> bool {
    if kind <= 4u { return true; }
    if kind >= 16u && kind < 32u { return box_family_uses_box(kind); }
    if kind >= 32u && kind < 56u { return gather_family_uses_box(kind); }
    return false;
}

fn read_at(offset: u32, position: vec2<u32>) -> Texel {
    let i = word_at(offset, position);
    return Texel(bitcast<vec4<f32>>(vec4(fields[i], fields[i + 1u], fields[i + 2u], fields[i + 3u])), bitcast<f32>(fields[i + 4u]));
}

fn write_at(offset: u32, position: vec2<u32>, texel: Texel) {
    let i = word_at(offset, position);
    let value = bitcast<vec4<u32>>(texel.value);
    fields[i] = value.x;
    fields[i + 1u] = value.y;
    fields[i + 2u] = value.z;
    fields[i + 3u] = value.w;
    fields[i + 4u] = bitcast<u32>(texel.coverage);
}

fn original_at(position: vec2<u32>) -> Texel {
    let texel = read_at(params.buffers.x, position);
    if texel.coverage <= 0.0 { return EMPTY; }
    return texel;
}

fn round_fixed(value: vec4<f32>) -> vec4<f32> {
    let whole = floor(value);
    return whole + select(vec4(0.0), vec4(1.0), value - whole >= vec4(0.5));
}

fn box_sample(position: vec2<u32>) -> Texel {
    if params.mode.w == 0u { return read_at(params.buffers.y, position); }
    let original = original_at(position);
    let finite = abs(original.value) <= vec4(3.402823466e38);
    let value = select(vec4(0.0), clamp(original.value, vec4(-1e6), vec4(1e6)), finite);
    return Texel(sign(value) * round_fixed(abs(value) * FIX) / FIX, original.coverage);
}

struct BoxSum {
    sum: Texel,
    correction: Texel,
    nonzero: vec4<i32>,
    covered: i32,
}

// Compensate sliding sums where geometric support falls close to zero
fn add_box_sample(acc: BoxSum, texel: Texel, weight: f32) -> BoxSum {
    let rgb = texel.value * weight - acc.correction.value;
    let coverage = texel.coverage * weight - acc.correction.coverage;
    let sum = Texel(acc.sum.value + rgb, acc.sum.coverage + coverage);
    let nonzero = acc.nonzero + select(vec4(0), vec4(i32(weight)), texel.value != vec4(0.0));
    let covered = acc.covered + select(0, i32(weight), texel.coverage != 0.0);
    return BoxSum(sum, Texel((sum.value - acc.sum.value) - rgb, (sum.coverage - acc.sum.coverage) - coverage), nonzero, covered);
}

// Reuse the row segment's initial sum as its window advances
fn box_segment(line: u32, vertical: bool, first: u32, last: u32, chunk: vec2<u32>) {
    let start = max(chunk.x, first);
    let end = min(chunk.y, last);
    if start >= end { return; }
    let radius = params.mode.x;
    let reciprocal = 1.0 / f32(radius * 2u + 1u);
    var acc = BoxSum(EMPTY, EMPTY, vec4(0), 0);
    for (var index = max(start - min(start, radius), first); index < min(start + radius + 1u, last); index++) {
        let point = vec2(index, line);
        acc = add_box_sample(acc, box_sample(select(point, point.yx, vertical)), 1.0);
    }
    for (var index = start; index < end; index++) {
        let point = vec2(index, line);

        // Exact zero coverage prevents sparse Replace from blending an empty texel
        let value = select(vec4(0.0), round_fixed(acc.sum.value * reciprocal * FIX) / FIX, acc.nonzero > vec4(0));
        let coverage = select(0.0, round_fixed(vec4(max(acc.sum.coverage, 0.0) * reciprocal * FIX)).x / FIX, acc.covered > 0);
        write_at(params.buffers.z, select(point, point.yx, vertical), Texel(value, coverage));
        let next = index + radius + 1u;
        if next < last {
            let added = vec2(next, line);
            acc = add_box_sample(acc, box_sample(select(added, added.yx, vertical)), 1.0);
        }
        if index >= first + radius {
            let previous = vec2(index - radius, line);
            acc = add_box_sample(acc, box_sample(select(previous, previous.yx, vertical)), -1.0);
        }
    }
}

// Compute sums separately for each nonwrapping copy
@compute @workgroup_size(64)
fn box_blur(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let vertical = params.buffers.w != 0u;
    let size = select(params.rect.zw, params.rect.wz, vertical);

    // A dispatch split by lines (NeighbourhoodGpu::run under a work budget) starts at line stage.z
    let line = id.x + params.stage.z;
    if line >= size.y { return; }
    let span = (size.x + groups.y - 1u) / groups.y;
    let chunk = vec2(id.y * span, (id.y + 1u) * span);
    if stage_wraps() {
        box_segment(line, vertical, 0u, size.x, chunk);
        return;
    }

    let length = i32(size.x);
    let first = u32(clamp(select(params.bounds.x, params.bounds.y, vertical), 0, length));
    let last = u32(clamp(select(params.bounds.z, params.bounds.w, vertical), 0, length));
    box_segment(line, vertical, 0u, first, chunk);
    box_segment(line, vertical, first, last, chunk);
    box_segment(line, vertical, last, size.x, chunk);
}

fn filtered_box(original: vec4<f32>, blurred: vec4<f32>) -> vec4<f32> {
    switch params.mode.y {
        case 1u: { return original + params.weights.y * (original - blurred); }
        case 2u: { return vec4(original.rgb - blurred.rgb + params.weights.w * original.a, original.a); }
        case 3u: {
            let side = sign(original.rgb);
            let distance = abs(original.rgb);
            return vec4(side * min(distance, max(2.0 * blurred.rgb * side - distance, vec3(0.0))), original.a);
        }

        case 4u: { return vec4(original.rgb + params.weights.y * blurred.rgb, original.a); }
        case 0u: { return blurred; }
        default: {
            let kind = params.mode.y;
            if kind >= 16u && kind < 32u { return box_family_filtered(original, blurred); }
            if kind >= 32u && kind < 56u { return gather_family_filtered(original, blurred); }
            return blurred;
        }
    }
}

fn add_weighted(acc: Texel, point: vec2<i32>, weight: f32) -> Texel {
    if weight <= 0.0 || any(point < vec2(0)) || any(point >= vec2<i32>(params.rect.zw)) { return acc; }

    // A stage that does not wrap reads nothing across the set's edges
    if !stage_wraps() && any(copy_of(point) != output_copy) { return acc; }
    let texel = original_at(vec2<u32>(point));
    return Texel(acc.value + texel.value * weight, acc.coverage + texel.coverage * weight);
}

// Use absolute coordinates so cropping or splitting a dispatch preserves the sample position
fn sample_field(acc: Texel, point: vec2<f32>) -> Texel {
    if !all(abs(point) <= vec2(3.402823466e38)) { return acc; }

    // Derive weights from the same floor used for lookup to avoid fused multiply-add disagreement
    let cell = floor(point);
    let base = vec2<i32>(cell) - field_origin();
    let fraction = clamp(point - cell, vec2(0.0), vec2(1.0));
    let rest = 1.0 - fraction;
    var result = add_weighted(acc, base, rest.x * rest.y);
    result = add_weighted(result, base + vec2(1, 0), fraction.x * rest.y);
    result = add_weighted(result, base + vec2(0, 1), rest.x * fraction.y);
    return add_weighted(result, base + 1, fraction.x * fraction.y);
}

fn normalized_or(sample: Texel, original: vec4<f32>) -> vec4<f32> {
    if sample.coverage > MIN_WEIGHT { return sample.value / sample.coverage; }
    return original;
}

fn height_noise(point: vec2<f32>, delta: vec2<f32>, seed: u32) -> f32 {
    return fbm(vec3(point * params.weights.z + delta, 0.0), 3u, seed, true);
}

fn warp_offset(point: vec2<f32>, seed: u32, radius: f32) -> f32 {
    return clamp((height_noise(point, vec2(0.0), seed) - 0.5) * 3.0, -1.0, 1.0) * radius;
}

// Texels between two reads along a directional blur (eval.rs `TEXELS_PER_LINE_READ`)
const LINE_READ_STRIDE: f32 = 2.0;

fn gathered(point: vec2<f32>, original: vec4<f32>) -> vec4<f32> {
    let radius = f32(params.mode.x);
    let n = max(i32(ceil(radius / LINE_READ_STRIDE)), 1);
    let step = radius / f32(n);
    let seed = params.mode.z;

    // Generate periodic noise and cell coordinates in the texel's home period
    let shift = vec2<f32>(periodic_copy(vec2<i32>(point) - field_origin()) * (params.bounds.zw - params.bounds.xy));
    let home = point - shift;
    var acc = EMPTY;
    switch params.mode.y {
        case 5u: {
            // Each read takes the middle of the texels since the one before it (eval.rs gather)
            let middle = max(step - 1.0, 0.0) / 2.0;
            for (var i = -n; i <= n; i++) {
                acc = sample_field(acc, point + params.direction.xy * (f32(i) * step - f32(sign(i)) * middle));
            }
        }
        case 6u: {
            let offset = vec2(warp_offset(home, seed, radius), warp_offset(home, seed ^ 0x5bd1e995u, radius));
            acc = sample_field(acc, point + offset);
        }
        case 7u: {
            acc = sample_field(acc, point + params.direction.xy * warp_offset(home, seed, radius));
        }
        case 8u: {
            let left = normalized_or(sample_field(EMPTY, point - vec2(radius, 0.0)), original);
            let right = normalized_or(sample_field(EMPTY, point + vec2(radius, 0.0)), original);
            let top = normalized_or(sample_field(EMPTY, point - vec2(0.0, radius)), original);
            let bottom = normalized_or(sample_field(EMPTY, point + vec2(0.0, radius)), original);
            let dx = right.rgb - left.rgb;
            let dy = bottom.rgb - top.rgb;
            let gradient = min(sqrt(dx * dx + dy * dy), vec3(1.0));
            return vec4(gradient * original.a, original.a);
        }

        case 9u: {
            let d = vec2(
                height_noise(home, vec2(-0.01, 0.0), seed) - height_noise(home, vec2(0.01, 0.0), seed),
                height_noise(home, vec2(0.0, -0.01), seed) - height_noise(home, vec2(0.0, 0.01), seed),
            );
            let direction = d / max(length(d), 1e-20);
            for (var i = 0; i <= n; i++) {
                acc = sample_field(acc, point + direction * (f32(i) * step));
            }
        }

        // Test probe (INPUT_PROBE in Rust): the stage's input colours at the texel, summed
        case 15u: {
            let local = vec2<u32>(vec2<i32>(point) - field_origin());
            return vec4((input_color_at(local) + input2_color_at(local)) * original.a, original.a);
        }

        case 10u: {
            let center = (floor(home / radius) + 0.5) * radius - 0.5 + shift;
            acc = sample_field(acc, center);
        }
        default: {
            let kind = params.mode.y;
            if kind >= 16u && kind < 32u { return box_family_gathered(point, original); }
            if kind >= 32u && kind < 56u { return gather_family_gathered(point, original); }
            return original;
        }
    }
    return normalized_or(acc, original);
}

@compute @workgroup_size(8, 8)
fn apply_neighbourhood(@builtin(global_invocation_id) id: vec3<u32>) {
    // A dispatch split by rows (NeighbourhoodGpu::run under a work budget) starts at row stage.z
    let point = vec2(id.x, id.y + params.stage.z);
    if any(point >= params.rect.zw) { return; }
    let original = original_at(point);
    var filtered = original.value;
    output_copy = copy_of(vec2<i32>(point));
    if original.coverage > 0.0 {
        if uses_box_kind(params.mode.y) {
            let blurred = read_at(params.buffers.y, point);
            if blurred.coverage > MIN_WEIGHT {
                filtered = filtered_box(original.value, blurred.value / blurred.coverage);
            }
        } else {
            filtered = gathered(vec2<f32>(vec2<i32>(point) + field_origin()), original.value);
        }
        filtered = original.value + (filtered - original.value) * params.weights.x;
    }
    write_at(params.buffers.z, point, Texel(filtered, original.coverage));
}

// Floor division (WGSL's rounds towards zero), for cells of a field whose origin lies below zero
fn floor_div_cells(value: vec2<i32>, cell: i32) -> vec2<i32> {
    let quotient = value / cell;
    return quotient - select(vec2(0), vec2(1), (value % cell != vec2(0)) & (value < vec2(0)));
}

fn first_cell() -> vec2<i32> {
    return floor_div_cells(field_origin(), i32(params.mode.x));
}

fn cell_extent() -> vec2<i32> {
    let cell = i32(params.mode.x);
    return floor_div_cells(field_origin() + vec2<i32>(params.rect.zw) + vec2(cell - 1), cell) - first_cell();
}

@compute @workgroup_size(8, 8)
fn average_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= cell_extent()) { return; }
    let cell = i32(params.mode.x);
    let origin = (first_cell() + vec2<i32>(id.xy)) * cell;
    let first = vec2<u32>(max(origin, field_origin()) - field_origin());
    let end = vec2<u32>(min(origin + vec2(cell), field_origin() + vec2<i32>(params.rect.zw)) - field_origin());
    var sum = 0.0;
    var count = 0u;
    for (var y = first.y; y < end.y; y++) {
        for (var x = first.x; x < end.x; x++) {
            let sample = original_at(vec2(x, y));
            if sample.coverage > 0.0 {
                sum += sample.value.x;
                count += 1u;
            }
        }
    }
    let value = sum / f32(max(count, 1u));
    write_at(params.buffers.y, id.xy, Texel(vec4(value, 0.0, 0.0, 1.0), select(0.0, 1.0, count != 0u)));
}

// Clamp generator cells to the current copy of the set
fn cell_corner(point: vec2<i32>, weight: f32, cells: vec4<i32>) -> vec2<f32> {
    let cell = vec2<u32>(clamp(point, cells.xy, cells.zw));
    let sample = read_at(params.buffers.y, cell);
    return vec2(sample.value.x, 1.0) * (weight * sample.coverage);
}

@compute @workgroup_size(8, 8)
fn interpolate_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.rect.zw) { return; }
    let original = original_at(id.xy);
    var value = original.value.x;
    if original.coverage > 0.0 {
        let position = (vec2<f32>(field_origin() + vec2<i32>(id.xy)) + 0.5) / f32(params.mode.x) - 0.5 - vec2<f32>(first_cell());

        // The weights from the same floor as the cells (sample_field)
        let floored = floor(position);
        let cell = vec2<i32>(floored);
        let f = clamp(position - floored, vec2(0.0), vec2(1.0));
        let segment = copy_segment(vec2<i32>(id.xy));
        let size = i32(params.mode.x);
        let first = floor_div_cells(field_origin() + segment.xy, size) - first_cell();
        let last = min(floor_div_cells(field_origin() + segment.zw - 1, size) - first_cell(), cell_extent() - 1);
        let cells = vec4(max(first, vec2(0)), last);
        let weighted = cell_corner(cell, (1.0 - f.x) * (1.0 - f.y), cells)
            + cell_corner(cell + vec2(1, 0), f.x * (1.0 - f.y), cells)
            + cell_corner(cell + vec2(0, 1), (1.0 - f.x) * f.y, cells)
            + cell_corner(cell + vec2(1), f.x * f.y, cells);
        if weighted.y > MIN_WEIGHT {
            value = weighted.x / weighted.y;
        }
    }
    write_at(params.buffers.z, id.xy, Texel(vec4(value, original.value.yzw), original.coverage));
}

// Copy the compact stage field into its persistent whole-set output stripe
@compute @workgroup_size(8, 8)
fn copy_field(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.mode.y || id.y >= params.mode.z { return; }
    let source_word = word_at(params.buffers.x, params.rect.xy + id.xy);
    let target_word = params.buffers.z + ((params.mode.w + id.y) * params.mode.x + id.x) * params.field_layout.x;
    for (var word = 0u; word < params.field_layout.x; word++) {
        fields[target_word + word] = fields[source_word + word];
    }
}
