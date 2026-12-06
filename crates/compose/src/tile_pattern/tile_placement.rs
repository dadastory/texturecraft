use texturecraft_geom::glam::Vec2;

/// The part of a tile's evaluation that is constant across every image texel.
#[derive(Clone, Copy, Debug)]
pub struct TilePlacement {
    pub center: Vec2,
    pub size: Vec2,
    pub radius: Vec2,
    /// Sine and cosine of the clockwise screen-space rotation.
    pub rotation: [f32; 2],
    pub quarter_turns: u32,
    pub mirrors: [bool; 2],
    pub input: Option<usize>,
    pub luminance: f32,
}
