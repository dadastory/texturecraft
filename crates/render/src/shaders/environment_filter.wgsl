// GGX half vectors and source mip levels come from the CPU lighting oracle.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;
@group(0) @binding(2) var result: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> taps: array<vec4<f32>, 128>;

const PI: f32 = 3.14159265359;

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) pos: vec3<u32>) {
    let size = textureDimensions(result);
    if any(pos.xy >= size) { return; }
    let uv = (vec2<f32>(pos.xy) + 0.5) / vec2<f32>(size);
    let theta = PI * uv.y;
    let phi = 2.0 * PI * uv.x;
    let n = vec3<f32>(sin(theta)*cos(phi),cos(theta),sin(theta)*sin(phi));
    let up = select(vec3<f32>(1,0,0),vec3<f32>(0,1,0),abs(n.y) < 0.999);
    let tx = normalize(cross(up,n));
    let ty = cross(n,tx);
    var sum = vec3<f32>(0);
    var weights = 0.0;
    for (var i = 0u; i < 128u; i++) {
        let tap = taps[i];
        let weight = 2.0*tap.z*tap.z-1.0;
        if weight <= 0.0 { break; }
        let d = (tx*tap.x + ty*tap.y + n*tap.z) * (2.0*tap.z) - n;
        let sample_uv = vec2<f32>(atan2(d.z,d.x)/(2.0*PI),acos(clamp(d.y,-1.0,1.0))/PI);
        sum += textureSampleLevel(source, filtering, sample_uv, tap.w).rgb * weight;
        weights += weight;
    }
    textureStore(result,pos.xy,vec4<f32>(sum/max(weights,1e-6),1));
}

@compute @workgroup_size(8,8)
fn build_pyramid(@builtin(global_invocation_id) pos: vec3<u32>) {
    let size = textureDimensions(result);
    if any(pos.xy >= size) { return; }
    let prev = textureDimensions(source,0);
    var c = vec3<f32>(0);
    if all(size == prev) {
        c = min(textureLoad(source,vec2<i32>(pos.xy),0).rgb,vec3<f32>(64.0));
    } else {
        for (var y = 0u; y < 2u; y++) {
            for (var x = 0u; x < 2u; x++) {
                let p = vec2<i32>(i32((2u*pos.x+x)%prev.x),i32(min(2u*pos.y+y,prev.y-1u)));
                c += textureLoad(source,p,0).rgb * 0.25;
            }
        }
    }
    textureStore(result,pos.xy,vec4<f32>(c,1));
}
