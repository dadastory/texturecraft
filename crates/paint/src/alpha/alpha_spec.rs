/// What the GPU generator needs to draw one library alpha with its settings: the generator
/// (`kind`), its seed, its scalar settings and its items (lines, drops, strands or glyph strokes
/// as vec4s), each laid out as `alpha_gen.wgsl` reads them
#[derive(Clone, Debug, PartialEq)]
pub struct AlphaSpec {
    pub kind: u32,
    pub seed: u32,
    pub values: [f32; 8],
    pub items: Vec<[f32; 4]>,
}
