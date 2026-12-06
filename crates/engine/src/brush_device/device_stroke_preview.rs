use super::{BTreeMap, Channel, DeviceStroke, PaintTarget};

pub struct DeviceStrokePreview<'a> {
    pub ts: usize,
    pub target: PaintTarget,
    pub values: &'a BTreeMap<Channel, [f32; 3]>,
    pub mask_value: f32,
    /// The image resource whose gray a mask stroke paints per texel in place of `mask_value`.
    pub mask_image: Option<&'a str>,
    pub opacity: f32,
    /// The Eraser: the stroke scales the target's paint and coverage down instead of painting.
    pub erase: bool,
    /// A clone or smudge: the stroke paints the values its device carries in place of `values`
    /// or the mask gray.
    pub pickup: bool,
    pub stroke: &'a dyn DeviceStroke,
}
