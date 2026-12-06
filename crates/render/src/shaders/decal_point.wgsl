// A decal's sample position and coverage, or the texel if sampling is complete
struct DecalPoint {
    uv: vec2<f32>,
    coverage: f32,
    done: bool,
    texel: vec4<f32>,
}
