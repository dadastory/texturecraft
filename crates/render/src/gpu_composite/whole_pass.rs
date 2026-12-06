/// The whole-set pre-pass of one stack: its stages (a contiguous run of slots), the outputs of
/// [`super::WholeSet::outputs`] among them, the reach of its fields, and how far past the set's edges
/// its fields reach in a wrapping program (the stages at and below its topmost wrapping stage;
/// a stage that does not wrap reads only the set, its own copy).
#[derive(Debug, PartialEq)]
pub(super) struct WholePass {
    pub(super) stages: Vec<usize>,
    pub(super) outputs: Vec<usize>,
    pub(super) reach: u32,
    pub(super) past_edges: u32,
    /// The working fields its kernels use besides the original ([`super::NeighbourhoodFilter::blur_fields`])
    pub(super) blur_fields: u32,
}

impl WholePass {
    /// The compact slot table (`whole_compact` in composite.wgsl): the pass's stages take slots
    /// 0.., the working fields the next three. Not active when its stages are not contiguous.
    pub(super) fn compact(&self, fields: u32) -> [u32; 4] {
        let (Some(&first), Some(&last)) = (self.stages.first(), self.stages.last()) else { return [0; 4] };
        if last + 1 - first != self.stages.len() {
            return [0, 0, fields, 0];
        }

        [first as u32, self.stages.len() as u32, fields, 1]
    }

    /// The slot `slot` takes in the pass's working space ([`Self::compact`]).
    pub(super) fn slot(&self, slot: u32, fields: u32) -> u32 {
        match self.compact(fields) {
            [_, count, fields, 1] if slot >= fields => count + slot - fields,
            [base, _, _, 1] => slot - base,
            _ => slot,
        }
    }

    /// Field slots of the pass's working space: its stages, the original and the working fields
    /// its kernels use
    pub(super) fn slots(&self, fields: u32) -> u64 {
        match self.compact(fields) {
            [_, count, _, 1] => u64::from(count) + 1 + u64::from(self.blur_fields),
            _ => u64::from(fields) + 3,
        }
    }

    /// The kernels' working fields: the ones the pass has, else the original (never read then)
    pub(super) fn blur(&self, fields: u32, offset: impl Fn(u32) -> u32) -> [u32; 2] {
        let compact = self.compact(fields)[3] == 1;
        let field = |index: u32| if !compact || self.blur_fields > index { offset(fields + 1 + index) } else { offset(fields) };
        [field(0), field(1)]
    }
}
