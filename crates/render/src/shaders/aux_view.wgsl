// Auxiliary views use the same texel coordinates as the CPU mesh-map, image and ID-mask views

struct AuxParams {
    // 0: mesh map through the block scales, 1: image bilinear, 2: ID mask image at texel centres
    mode: u32,
    // Values per source texel (1: scalar, shown gray)
    components: u32,
    // Tile block side of the block scales (0: every tile fills its block)
    block: u32,
    // Blocks across in the block scales
    columns: u32,
    // The aux texture's size
    extent: vec2<u32>,
    // The texture set's size
    working: vec2<u32>,
    // The source's size in texels
    source: vec2<u32>,
    // Entries in the block scales
    scale_count: u32,
    pad: u32,
}

// Pack row-major source components across texture rows and then array layers
@group(0) @binding(0) var values: texture_2d_array<f32>;
@group(0) @binding(1) var scales: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: AuxParams;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(vec2(i << 1u, i) & vec2(2u));
    return vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn value(index: u32) -> f32 {
    let size = textureDimensions(values);
    let row = index / size.x;
    return textureLoad(values, vec2<u32>(index % size.x, row % size.y), row / size.y, 0).r;
}

fn texel(x: u32, y: u32) -> vec3<f32> {
    let first = (min(y, params.source.y - 1u) * params.source.x + min(x, params.source.x - 1u)) * params.components;
    if params.components == 1u {
        return vec3(value(first));
    }
    return vec3(value(first), value(first + 1u), value(first + 2u));
}

// Negative bake coordinates mark the unused part of a block
fn bake_uv(uv: vec2<f32>) -> vec2<f32> {
    if params.block == 0u {
        return uv;
    }

    let block = f32(params.block);
    let position = vec2(uv.x * f32(params.working.x) / block, uv.y * f32(params.working.y) / block);
    let origin = floor(position);
    let column = u32(origin.x);
    let row = u32(origin.y);
    var scale = 1.0;
    let index = row * params.columns + column;
    if column < params.columns && index < params.scale_count {
        scale = textureLoad(scales, vec2<u32>(index, 0u), 0).r;
    }
    let local = (position - origin) / scale;
    if any(local < vec2(0.0)) || any(local >= vec2(1.0)) {
        return vec2(-1.0);
    }
    return vec2((origin.x + local.x) * block / f32(params.working.x), (origin.y + local.y) * block / f32(params.working.y));
}

fn mesh_map(p: vec2<u32>) -> vec3<f32> {
    let uv = vec2((f32(p.x) + 0.5) / f32(params.extent.x), (f32(p.y) + 0.5) / f32(params.extent.y));
    let bake = bake_uv(uv);
    if bake.x < 0.0 {
        return vec3(0.5);
    }
    return texel(u32(bake.x * f32(params.source.x)), u32(bake.y * f32(params.source.y)));
}

fn image(p: vec2<u32>) -> vec3<f32> {
    let u = max((f32(p.x) + 0.5) / f32(params.extent.x) * f32(params.source.x) - 0.5, 0.0);
    let v = max((f32(p.y) + 0.5) / f32(params.extent.y) * f32(params.source.y) - 0.5, 0.0);
    let x0 = u32(floor(u));
    let y0 = u32(floor(v));
    let fx = fract(u);
    let fy = fract(v);
    let a = texel(x0, y0);
    let b = texel(x0 + 1u, y0);
    let c = texel(x0, y0 + 1u);
    let d = texel(x0 + 1u, y0 + 1u);
    return (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy;
}

// The centre of the texture set texel under view pixel `pixel` of `count`, across `extent` texels
fn texel_centre(pixel: u32, count: u32, extent: u32) -> f32 {
    let texel = min(floor((f32(pixel) + 0.5) / f32(count) * f32(extent)), f32(extent - 1u));
    return (texel + 0.5) / f32(extent);
}

fn id_mask(p: vec2<u32>) -> vec3<f32> {
    let u = texel_centre(p.x, params.extent.x, params.working.x);
    let v = texel_centre(p.y, params.extent.y, params.working.y);

    // The image's nearest texel, wrapping as `ImageRes::sample_nearest` does
    let x = i32(floor(u * f32(params.source.x)));
    let y = i32(floor(v * f32(params.source.y)));
    let size = vec2<i32>(params.source);
    return texel(u32(((x % size.x) + size.x) % size.x), u32(((y % size.y) + size.y) % size.y));
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<u32>(position.xy);
    var color: vec3<f32>;
    switch params.mode {
        case 0u: { color = mesh_map(p); }
        case 1u: { color = image(p); }
        default: { color = id_mask(p); }
    }

    // Quantize as the CPU views do (stored values, no color conversion)
    return vec4(floor(clamp(color, vec3(0.0), vec3(1.0)) * 255.0 + 0.5) / 255.0, 1.0);
}
