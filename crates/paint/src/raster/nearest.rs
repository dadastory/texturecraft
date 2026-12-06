/// The footprint texels nearest a stamp center in one triangle's volume: the nearest squared
/// distance, and the texels (row-major index) that may tie with the nearest of all triangles,
/// with their squared distance less the tie allowance.
#[derive(Debug)]
pub(super) struct Nearest {
    pub(super) distance: f32,
    pub(super) candidates: Vec<(u64, f32)>,
}

impl Nearest {
    pub(super) fn new() -> Self {
        Nearest { distance: f32::MAX, candidates: Vec::new() }
    }

    pub(super) fn add(&mut self, index: u64, distance: f32, tie: f32) {
        self.distance = self.distance.min(distance);

        // A texel beyond this triangle's nearest by more than its allowance never ties
        if distance - tie <= self.distance {
            self.candidates.push((index, distance - tie));
        }
    }

    /// The texel center (in texels) of the first row-major texel tied with the nearest of
    /// `parts`; the origin when no texel lies in the volume
    pub(super) fn center<'a>(parts: impl Iterator<Item = &'a Nearest> + Clone, width: u32) -> [f32; 2] {
        let nearest = parts.clone().map(|part| part.distance).fold(f32::MAX, f32::min);
        let first = parts.flat_map(|part| &part.candidates).filter(|(_, reach)| *reach <= nearest).map(|(index, _)| *index).min();
        first.map_or([0.0; 2], |index| [(index % u64::from(width)) as f32 + 0.5, (index / u64::from(width)) as f32 + 0.5])
    }
}
