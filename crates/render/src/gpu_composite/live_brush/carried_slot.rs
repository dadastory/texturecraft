use super::CARRIED_ALPHA;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarriedSlot {
    pub color: bool,
    pub layer: u32,
    pub component: u32,
    /// The channel's own stroke alpha, an R16 layer of the scalar map (a source with per-channel
    /// coverage); None: the stroke alpha
    pub alpha: Option<u32>,
}

impl CarriedSlot {
    /// The operation word `ext[3]` of a live paint operation that reads this slot (composite_brush.wgsl
    /// `carried_value`): bit 0 set, bit 1 color, bits 2-3 the component, bits 4-15 the layer; with
    /// the channel's own alpha bit 16 and its layer from bit 17
    pub(in super::super) fn descriptor(self) -> u32 {
        let alpha = self.alpha.map_or(0, |layer| CARRIED_ALPHA | (layer << 17));
        1 | (u32::from(self.color) << 1) | ((self.component & 3) << 2) | ((self.layer & 0xfff) << 4) | alpha
    }
}
