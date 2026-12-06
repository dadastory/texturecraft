// The input preview is at most 128 texels on its longest side
@group(0) @binding(0) var preview: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>>;

@compute @workgroup_size(8, 8)
fn count(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(preview)) { return; }

    let texel = textureLoad(preview, id.xy, 0);
    if texel.a == 0.0 { return; }

    let indices = vec4<u32>(round(texel * 255.0));
    if arrayLength(&bins) == 64u {
        atomicAdd(&bins[indices.r], 1u);
        return;
    }

    atomicAdd(&bins[indices.r], 1u);
    atomicAdd(&bins[64u + indices.g], 1u);
    atomicAdd(&bins[128u + indices.b], 1u);
    atomicAdd(&bins[192u + indices.a - 1u], 1u);
}
