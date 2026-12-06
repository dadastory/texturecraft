// Eye-depth ties keep the first mesh triangle, as the software raster does

struct Params {
    width: u32,
    height: u32,
    job_count: u32,
    // Invocations per dispatch row (a large mesh dispatches in two dimensions)
    row_stride: u32,
    depth_min: f32,
    depth_max: f32,
    edge_tolerance: f32,
    min_area: f32,
    scale: vec2<f32>,
    ortho: u32,
    tile_side: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
// Per vertex: screen x, y (pixels, origin top-left), depth key, and 1 when in front of the camera
@group(0) @binding(1) var<storage, read> vertices: array<vec4<f32>>;
// A job holds three vertices and a triangle ID, or a triangle job index and tile offset
@group(0) @binding(2) var<storage, read> triangles: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read_write> depth: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> nearest: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> distance: array<f32>;

const EMPTY: f32 = 3.40282347e38;
const NO_TRIANGLE: u32 = 0xffffffffu;
// Marks a triangle recorded within the tolerance only: an exact depth match has priority
const TOLERATED: u32 = 0x80000000u;

// A depth key as an unsigned number with the same order
fn ordered(key: f32) -> u32 {
    let bits = bitcast<u32>(key);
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

fn perp_dot(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

@compute @workgroup_size(64)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.y * params.row_stride + id.x;
    if at >= params.width * params.height {
        return;
    }
    atomicStore(&depth[at], ordered(EMPTY));
    // Without recorded triangles the binding holds one element only
    if at < arrayLength(&nearest) {
        atomicStore(&nearest[at], NO_TRIANGLE);
    }
}

// Each invocation handles one triangle tile for the minimum-depth or triangle-ID pass
fn raster(index: u32, record: bool) {
    if index >= params.job_count {
        return;
    }
    var triangle = triangles[index];
    var offset = vec2<u32>(0u);
    if triangle.w == NO_TRIANGLE {
        offset = triangle.yz;
        triangle = triangles[triangle.x];
    }

    let a = vertices[triangle.x];
    let b = vertices[triangle.y];
    let c = vertices[triangle.z];
    if a.w == 0.0 || b.w == 0.0 || c.w == 0.0 {
        return;
    }
    let size = vec2<f32>(f32(params.width), f32(params.height));
    let area = perp_dot(b.xy - a.xy, c.xy - a.xy);
    if abs(area) < params.min_area {
        return;
    }

    let low = floor(min(a.xy, min(b.xy, c.xy)));
    let high = ceil(max(a.xy, max(b.xy, c.xy)));
    let first = vec2<u32>(clamp(low, vec2<f32>(0.0), size)) + offset;
    let end = min(vec2<u32>(clamp(high, vec2<f32>(0.0), size)), first + params.tile_side);
    let tolerance = -params.edge_tolerance;
    for (var row = first.y; row < end.y; row++) {
        for (var column = first.x; column < end.x; column++) {
            let sample = vec2<f32>(f32(column) + 0.5, f32(row) + 0.5);
            let first = perp_dot(c.xy - b.xy, sample - b.xy) / area;
            let second = perp_dot(a.xy - c.xy, sample - c.xy) / area;
            let third = 1.0 - first - second;
            if first < tolerance || second < tolerance || third < tolerance {
                continue;
            }

            let key = first * a.z + second * b.z + third * c.z;
            if !(key >= params.depth_min && key <= params.depth_max) {
                continue;
            }

            let at = row * params.width + column;
            if record {
                // Separate pipelines can round a key differently, so exact matches outrank one-step ties
                let stored = atomicLoad(&depth[at]);
                let mine = ordered(key);
                if mine == stored {
                    atomicMin(&nearest[at], triangle.w);
                } else if max(stored, mine) - min(stored, mine) <= 1u {
                    atomicMin(&nearest[at], triangle.w | TOLERATED);
                }
            } else {
                atomicMin(&depth[at], ordered(key));
            }
        }
    }
}

@compute @workgroup_size(64)
fn nearest_depth(@builtin(global_invocation_id) id: vec3<u32>) {
    raster(id.y * params.row_stride + id.x, false);
}

@compute @workgroup_size(64)
fn nearest_triangle(@builtin(global_invocation_id) id: vec3<u32>) {
    raster(id.y * params.row_stride + id.x, true);
}

// Each pixel's nearest depth key as the eye distance brush visibility queries read
@compute @workgroup_size(64)
fn eye_distance(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = id.y * params.row_stride + id.x;
    if at >= params.width * params.height {
        return;
    }

    // The recorded triangle's number without nearest_triangle's mark
    if at < arrayLength(&nearest) {
        let recorded = atomicLoad(&nearest[at]);
        if recorded != NO_TRIANGLE {
            atomicStore(&nearest[at], recorded & ~TOLERATED);
        }
    }
    let key = unordered(atomicLoad(&depth[at]));
    if key == EMPTY {
        distance[at] = EMPTY;
        return;
    }
    let column = at % params.width;
    let row = at / params.width;
    let view_x = ((f32(column) + 0.5) / f32(params.width) * 2.0 - 1.0) / params.scale.x;
    let view_y = (1.0 - (f32(row) + 0.5) / f32(params.height) * 2.0) / params.scale.y;
    let radial_squared = view_x * view_x + view_y * view_y;
    if params.ortho != 0u {
        distance[at] = sqrt(radial_squared + key * key);
    } else {
        distance[at] = sqrt(radial_squared + 1.0) / -key;
    }
}
