use super::{DabValues, VALUE_BYTES, dab_shared::DabShared, floats::Floats, per_dab::PerDab, reader::Reader, seed_values::SeedValues, seeds::Seeds};

/// A stroke's flow, hardness, depth and seed, read for each dab.
pub(crate) struct SharedValues<'a> {
    flow: Floats<'a>,
    hardness: Floats<'a>,
    depth: Floats<'a>,
    seeds: SeedValues<'a>,
}

impl<'a> SharedValues<'a> {
    pub(crate) fn read(shared: &DabShared, count: u64, blob: &mut Reader<'a>) -> Option<Self> {
        let mut floats = |values: PerDab| match values {
            PerDab::Same(value) => Some(Floats::Same(value)),
            PerDab::Each(span) if span.count == count => blob.span(span, VALUE_BYTES).map(Floats::Each),
            PerDab::Each(_) => None,
        };
        let (flow, hardness, depth) = (floats(shared.flow)?, floats(shared.hardness)?, floats(shared.depth)?);
        let seeds = match shared.seeds {
            Seeds::Counting(first) => SeedValues::Counting(first),
            Seeds::Each(span) if span.count == count => SeedValues::Each(blob.span(span, VALUE_BYTES)?),
            Seeds::Each(_) => return None,
        };

        Some(Self { flow, hardness, depth, seeds })
    }

    pub(crate) fn next(&mut self) -> Option<DabValues> {
        let float = |values: &mut Floats<'_>| match values {
            Floats::Same(value) => Some(*value),
            Floats::Each(values) => values.f32(),
        };
        let seed = match &mut self.seeds {
            SeedValues::Counting(next) => {
                let seed = *next;
                *next = next.wrapping_add(1);
                seed
            }
            SeedValues::Each(seeds) => seeds.u32()?,
        };

        Some((float(&mut self.flow)?, float(&mut self.hardness)?, float(&mut self.depth)?, seed))
    }
}
