use super::{CompositeRegion, WholePass, WholeSet, packages};

/// The whole-set pre-pass of one update ([`super::FilterPlan::whole_set`]): the region of results the
/// bands read (source texels [x0, y0, x1, y1]: the update plus the bands' halo, a whole axis
/// where a wrapping program crosses the set's edge) and the stripes it is evaluated in.
pub(super) struct WholeSetPass {
    pub(super) stages: WholeSet,
    pub(super) region: [u32; 4],
    pub(super) size: (u32, u32),
    pub(super) wraps: bool,
    pub(super) texel_words: u32,
    /// The program's stage count: its first working field's slot
    pub(super) fields: u32,
    pub(super) stripe_rows: u32,
}

impl WholeSetPass {
    pub(super) fn plan(
        stages: WholeSet,
        (region, shift): (CompositeRegion, u32),
        size: (u32, u32),
        halo: u32,
        wraps: bool,
        texel_words: u32,
        stage_count: usize,
    ) -> Self {
        let axis = |min: u32, max: u32, side: u32| {
            let (low, high) = ((min << shift).saturating_sub(halo), (max << shift).saturating_add(halo));
            if wraps && ((min << shift) < halo || high > side) { [0, side] } else { [low, high.min(side)] }
        };
        let [x0, x1] = axis(region.min[0], region.max[0], size.0);
        let [y0, y1] = axis(region.min[1], region.max[1], size.1);
        Self { region: [x0, y0, x1, y1], size, wraps, texel_words, fields: stage_count as u32, stripe_rows: (y1 - y0).max(1), stages }
    }

    pub(super) fn result_words(&self) -> u64 {
        let [x0, y0, x1, y1] = self.region;
        u64::from(x1 - x0) * u64::from(y1 - y0) * u64::from(self.texel_words)
    }

    pub(super) fn result_bytes(&self) -> u64 {
        self.result_words() * self.stages.outputs.len() as u64 * 4
    }

    /// First word of output `index`'s results, after the working space ending at word `base`.
    pub(super) fn result_base(&self, base: u32, index: usize) -> u32 {
        (u64::from(base) + self.result_words() * index as u64) as u32
    }

    /// The field of `pass` for the stripe of `rows` from row `top`: the pass's reach on every
    /// side, clamped to the set, or in a wrapping program to the set plus how far the pass's
    /// fields reach past its edges (origin as i32 bits).
    pub(super) fn field_rect(&self, pass: &WholePass, top: u32, rows: u32) -> [u32; 4] {
        let [x0, _, x1, _] = self.region;
        let (left, right) = self.span(pass, x0, x1, self.size.0);
        let (upper, lower) = self.span(pass, top, top + rows, self.size.1);
        [left as i32 as u32, upper as i32 as u32, (right - left) as u32, (lower - upper) as u32]
    }

    /// `low..high` plus the pass's reach on both sides, clamped to the set (`side`) widened by
    /// the pass's reach past the edges in a wrapping program (periodic copies there).
    pub(super) fn span(&self, pass: &WholePass, low: u32, high: u32, side: u32) -> (i64, i64) {
        let reach = i64::from(pass.reach);
        let past = if self.wraps { i64::from(pass.past_edges) } else { 0 };
        ((i64::from(low) - reach).max(-past), (i64::from(high) + reach).min(i64::from(side) + past))
    }

    /// Bytes of the largest stripe's fields: the largest pass's slots over the stripe plus its
    /// reach, as `field_rect` clamps it.
    pub(super) fn stripe_bytes(&self) -> u64 {
        let [x0, _, x1, _] = self.region;
        self.stages
            .passes
            .iter()
            .map(|pass| {
                let (left, right) = self.span(pass, x0, x1, self.size.0);
                let past = if self.wraps { u64::from(pass.past_edges) } else { 0 };
                let rows = (u64::from(self.stripe_rows) + 2 * u64::from(pass.reach)).min(u64::from(self.size.1) + 2 * past);
                (right - left) as u64 * rows * pass.slots(self.fields) * u64::from(self.texel_words) * 4
            })
            .max()
            .unwrap_or(0)
    }

    /// The tallest stripes whose fields fit in `limit` bytes beside the results.
    pub(super) fn with_stripes(mut self, limit: u64) -> Result<Self, String> {
        while self.stripe_bytes() > limit {
            if self.stripe_rows <= 1 {
                return Err("A whole-set filter's stripe exceeds the adapter's working memory limit.".into());
            }

            self.stripe_rows = self.stripe_rows.div_ceil(2);
        }
        Ok(self)
    }

    /// The paint the stripe of `rows` from `top` reads: the stripe plus the pre-pass reach, the
    /// whole axis where a wrapping program crosses the set's edge.
    pub(super) fn paint_window(&self, size: (u32, u32), top: u32, rows: u32) -> ([u32; 2], [u32; 2]) {
        let reach = self.stages.reach;
        let [x0, _, x1, _] = self.region;
        let (y0, y1) = (top, top + rows);
        let axis = |low: u32, high: u32, side: u32| {
            if self.wraps && (low < reach || high.saturating_add(reach) > side) {
                (0, side)
            } else {
                (low.saturating_sub(reach), high.saturating_add(reach).min(side))
            }
        };
        let ((left, right), (upper, lower)) = (axis(x0, x1, size.0), axis(y0, y1, size.1));
        ([left, upper], [right, lower])
    }

    /// The band uniform's whole-set table: each output's slot plus one, its first word, the region.
    pub(super) fn write_uniform(&self, values: &mut [u32; packages::UNIFORM_WORDS], base: u32) {
        let table = &mut values[packages::WHOLE_SET..packages::WHOLE_SET + 12];
        for (entry, &index) in self.stages.entries.iter().enumerate() {
            table[entry] = self.stages.outputs[index] as u32 + 1;
            table[4 + entry] = self.result_base(base, index);
        }
        let [x0, y0, x1, y1] = self.region;
        table[8..].copy_from_slice(&[x0, y0, x1 - x0, y1 - y0]);
    }
}
