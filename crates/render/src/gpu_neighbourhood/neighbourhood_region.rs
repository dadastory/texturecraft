/// Source-pixel region [left, top, width, height], with disjoint field offsets in u32 words.
#[derive(Clone, Copy)]
pub(crate) struct NeighbourhoodRegion {
    pub(crate) rect: [u32; 4],
    pub(crate) original: u32,
    pub(crate) blur: [u32; 2],
    pub(crate) output: u32,
    /// Words per field texel ([`super::FIELD_WORDS`], or one more with the input word).
    pub(crate) field_words: u32,
    /// Bit 0: the original field carries input words; bit 1: this stage has an input of its own
    /// (`stage_linked` in WGSL); bit 2: the fields carry the input's colour in words 5..8
    /// (`input_color_at`).
    pub(crate) input: u32,
    /// The stage wraps: it reads the field's periodic copies past the set's edges.
    pub(crate) wrap: bool,
    /// The set in field-local texels [x0, y0, x1, y1]: in a wrapping program the field holds
    /// periodic copies of the set past its edges, and a stage that does not wrap never reads
    /// across these bounds (`bounds` and the segment checks in neighbourhood.wgsl). Without a
    /// wrapping stage the field lies inside the set and the bounds reach past it.
    pub(crate) bounds: [i32; 4],
}

impl NeighbourhoodRegion {
    pub(super) fn field_layout(self, words: [u32; 2]) -> [u32; 4] {
        [self.field_words, self.input, words[0], words[1]]
    }
}
