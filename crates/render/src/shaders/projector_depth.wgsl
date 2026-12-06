// Projector grids resolve equal nearness to the first mesh triangle, matching the CPU raster

struct Params {
    origin: vec2<f32>,
    cell: vec2<f32>,
    side: u32,
    triangle_count: u32,
    // Invocations per dispatch row (a large mesh dispatches in two dimensions)
    row_stride: u32,
    // Words per output row: three per cell, padded for the copy into the atlas
    row_words: u32,
    max_slope: f32,
    min_area: f32,
    edge_tolerance: f32,
    rows_per_invocation: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
// Per mesh corner: across, up and nearness in the view
@group(0) @binding(1) var<storage, read> corners: array<vec4<f32>>;
// Per triangle the view sees: its three corners
@group(0) @binding(2) var<storage, read> triangles: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read_write> nearness: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> nearest: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> front: array<f32>;

const NO_TRIANGLE: u32 = 0xffffffffu;

// A nearness as an unsigned number with the same order
fn ordered(value: f32) -> u32 {
    let bits = bitcast<u32>(value);
    if (bits & 0x80000000u) != 0u {
        return ~bits;
    }
    return bits | 0x80000000u;
}

fn unordered(bits: u32) -> f32 {
    if (bits & 0x80000000u) != 0u {
        return bitcast<f32>(bits & 0x7fffffffu);
    }
    return bitcast<f32>(~bits);
}

fn finite(value: f32) -> bool {
    return (bitcast<u32>(value) & 0x7f800000u) != 0x7f800000u;
}

// Twice the signed area of triangle a, b, q
fn edge(a: vec2<f32>, b: vec2<f32>, q: vec2<f32>) -> f32 {
    let ab = b - a;
    let aq = q - a;
    return ab.x * aq.y - ab.y * aq.x;
}

// The triangle's nearness slope across and up, or false where it is seen edge on
struct Plane {
    slope: vec2<f32>,
    seen: bool,
}

fn plane(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> Plane {
    let ab = b - a;
    let ac = c - a;
    let determinant = ab.x * ac.y - ab.y * ac.x;
    if !finite(determinant) || abs(determinant) < params.min_area {
        return Plane(vec2<f32>(0.0), false);
    }
    let slope = vec2<f32>((ab.z * ac.y - ac.z * ab.y) / determinant, (ab.x * ac.z - ac.x * ab.z) / determinant);
    return Plane(clamp(slope, vec2<f32>(-params.max_slope), vec2<f32>(params.max_slope)), true);
}

fn nearness_at(a: vec3<f32>, slope: vec2<f32>, x: u32, y: u32) -> f32 {
    let centre = vec2<f32>(f32(x) + 0.5, f32(y) + 0.5);
    return a.z + dot(slope, params.origin + centre * params.cell - a.xy);
}

@compute @workgroup_size(64)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.y * params.row_stride + id.x;
    if at >= params.side * params.side {
        return;
    }
    atomicStore(&nearness[at], ordered(bitcast<f32>(0xff800000u)));
    atomicStore(&nearest[at], NO_TRIANGLE);
}

// Restrict each invocation to its assigned rows in both depth and triangle passes
fn raster(index: u32, slice: u32, record: bool) {
    if index >= params.triangle_count {
        return;
    }
    let triangle = triangles[index];
    let a = corners[triangle.x].xyz;
    let b = corners[triangle.y].xyz;
    let c = corners[triangle.z].xyz;

    // Coverage at cell centres
    let pa = (a.xy - params.origin) / params.cell;
    let pb = (b.xy - params.origin) / params.cell;
    let pc = (c.xy - params.origin) / params.cell;
    let low = min(pa, min(pb, pc));
    let high = max(pa, max(pb, pc));
    let side = f32(params.side);
    let first = vec2<u32>(clamp(ceil(low - 0.5), vec2<f32>(0.0), vec2<f32>(side)));
    let end = vec2<u32>(clamp(floor(high - 0.5) + 1.0, vec2<f32>(0.0), vec2<f32>(side)));
    let first_row = first.y + slice * params.rows_per_invocation;
    let end_row = min(end.y, first_row + params.rows_per_invocation);
    if first_row >= end_row {
        return;
    }

    let surface = plane(a, b, c);
    if !surface.seen {
        return;
    }

    let area = edge(pa, pb, pc);
    let facing = select(1.0, -1.0, area < 0.0 || (area == 0.0 && bitcast<u32>(area) != 0u));
    let tolerance = -params.edge_tolerance * abs(area);
    for (var y = first_row; y < end_row; y++) {
        for (var x = first.x; x < end.x; x++) {
            let centre = vec2<f32>(f32(x) + 0.5, f32(y) + 0.5);
            // Written as "all inside" so a NaN weight rejects the cell, as on the CPU
            let inside = edge(pb, pc, centre) * facing >= tolerance && edge(pc, pa, centre) * facing >= tolerance && edge(pa, pb, centre) * facing >= tolerance;
            if !inside {
                continue;
            }

            let near = nearness_at(a, surface.slope, x, y);
            if !finite(near) {
                continue;
            }
            let at = y * params.side + x;
            if record {
                // Allow for rounding before slope terms cancel across separately compiled passes
                let kept = unordered(atomicLoad(&nearness[at]));
                let reach = abs(params.origin) + abs(centre * params.cell) + abs(a.xy);
                let terms = abs(a.z) + dot(abs(surface.slope), reach);
                if abs(near - kept) <= 4.0e-7 * terms {
                    atomicMin(&nearest[at], index);
                }
            } else {
                atomicMax(&nearness[at], ordered(near));
            }
        }
    }
}

@compute @workgroup_size(64)
fn nearest_nearness(@builtin(global_invocation_id) id: vec3<u32>) {
    raster(id.y * params.row_stride + id.x, id.z, false);
}

@compute @workgroup_size(64)
fn nearest_triangle(@builtin(global_invocation_id) id: vec3<u32>) {
    raster(id.y * params.row_stride + id.x, id.z, true);
}

// Each cell stores center nearness and slope, with negative infinity marking an empty cell
@compute @workgroup_size(64)
fn write_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.y * params.row_stride + id.x;
    if at >= params.side * params.side {
        return;
    }
    let x = at % params.side;
    let y = at / params.side;
    let out = y * params.row_words + x * 3u;
    let index = atomicLoad(&nearest[at]);
    if index == NO_TRIANGLE {
        front[out] = bitcast<f32>(0xff800000u);
        front[out + 1u] = 0.0;
        front[out + 2u] = 0.0;
        return;
    }
    let triangle = triangles[index];
    let a = corners[triangle.x].xyz;
    let surface = plane(a, corners[triangle.y].xyz, corners[triangle.z].xyz);
    front[out] = nearness_at(a, surface.slope, x, y);
    front[out + 1u] = surface.slope.x;
    front[out + 2u] = surface.slope.y;
}
