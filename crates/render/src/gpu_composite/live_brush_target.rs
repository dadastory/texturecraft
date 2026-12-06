use super::{BTreeMap, Channel, LayerId};

#[derive(Clone)]
pub enum LiveBrushTarget {
    Layer {
        layer: LayerId,
        values: BTreeMap<Channel, [f32; 3]>,
    },
    /// `image`: the image resource whose gray the stroke paints per texel instead of `value`.
    Mask {
        effect: LayerId,
        value: f32,
        image: Option<String>,
    },
}
