/// What a flatten capture program writes instead of the display maps: four f32 per texel (the
/// `capture` words of `composite.wgsl`, band uniform package slot 3)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlattenCapture {
    /// The destination slot captured (`channel_slot`)
    pub slot: u32,
    /// The layer alone: its content times its mask over nothing, as premultiplied value and
    /// coverage, its blending left out. Otherwise the slot's composited value
    pub alone: bool,
    /// With `alone`: the operation the layer's draw starts at, the stack before it composited as
    /// usual so its anchor points and material reach the layer (none: every draw is the layer)
    pub from: Option<u32>,
    /// Every slot's starting value in place of the channel defaults
    pub start: Option<f32>,
    /// In place of a slot: the mask of the folder whose group opens at this operation, worked
    /// out over the stack composited before it
    pub mask: Option<u32>,
}

impl FlattenCapture {
    /// The band uniform's package slot: the slot plus one (zero: no capture), the layer-alone
    /// mode, the start mode (each one, or two plus the operation it begins at), the start. A
    /// folder's mask: all ones, then the operation its group opens at last
    pub(crate) fn band_uniform(capture: Option<FlattenCapture>) -> [u32; 4] {
        capture.map_or([0; 4], |capture| {
            if let Some(at) = capture.mask {
                return [u32::MAX, 0, 0, at];
            }

            let at = |on: bool| if on { capture.from.map_or(1, |from| from + 2) } else { 0 };
            [capture.slot + 1, at(capture.alone), at(capture.start.is_some()), capture.start.unwrap_or(0.0).to_bits()]
        })
    }
}
