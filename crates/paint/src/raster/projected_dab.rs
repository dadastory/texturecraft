use texturecraft_compose::Stencil;
use texturecraft_geom::glam::Vec3;

use crate::StampBlending;

pub(super) struct ProjectedDab {
    pub strength: f32,
    pub previous_alpha: f32,
    pub owner: bool,
    color: [f32; 3],
    factor: f32,
}

impl ProjectedDab {
    pub fn sample(stencil: &Stencil, position: Vec3, strength: f32, owner: bool) -> Option<Self> {
        let (color, factor) = stencil.paint_world(position)?;
        (factor > 0.0).then_some(Self { strength, owner, previous_alpha: 0.0, color: color.unwrap_or_default(), factor })
    }

    pub fn coverage(&self) -> f32 {
        self.strength * self.factor
    }

    pub fn blend(&self, previous: [f32; 4], strength: f32, raw_alpha: f32, blending: StampBlending) -> [f32; 4] {
        if raw_alpha <= 0.0 {
            return [0.0; 4];
        }

        let [red, green, blue] = self.color;
        let sample = [red, green, blue, self.factor];
        if self.previous_alpha == 0.0 || previous == sample {
            return sample;
        }

        let old = self.previous_alpha * previous[3];
        let added = strength * self.factor;

        // Only the portion under this surface's stencil can receive another dab
        let (retained, incoming, coverage) = match blending {
            StampBlending::Normal => {
                let retained = old - strength * old.min(self.factor);
                (retained, added, retained + added)
            }
            StampBlending::Lighten if added > old => (0.0, added, added),
            StampBlending::Lighten => (old, 0.0, old),
            StampBlending::Add => (old, added, old.max((old + added).min(self.factor))),
        };

        let weight = retained + incoming;
        let color: [f32; 3] = std::array::from_fn(|index| (previous[index] * retained + self.color[index] * incoming) / weight);
        let factor = if self.factor == previous[3] { self.factor } else { (coverage / raw_alpha).clamp(0.0, 1.0) };
        [color[0], color[1], color[2], factor]
    }
}
