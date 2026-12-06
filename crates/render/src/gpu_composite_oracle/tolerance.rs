/// How far the GPU may differ from the CPU oracle (plan section 6).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tolerance {
    /// Largest difference of an 8-bit component, and of the 8-bit mask preview.
    pub(crate) lsb: u8,
    /// Largest difference of a half-float component (Height, Normal maps).
    pub(crate) f16: f32,
    /// Normal map texels compare by the dot product of their directions instead, when set.
    pub(crate) normal_dot: Option<f32>,
    /// Texels allowed beyond the limits: only for hard decisions (thresholds, steps, cell
    /// centres, nearest sampling, depth culling) on inputs chosen away from the boundary.
    pub(crate) flips: usize,
}

impl Tolerance {
    /// Point filters, sampling, projections and masks.
    pub(crate) const POINT: Self = Self { lsb: 1, f16: 0.001, normal_dot: None, flips: 0 };
    /// Bilinear image sampling.
    pub(crate) const BILINEAR: Self = Self { lsb: 2, f16: 0.003, normal_dot: None, flips: 0 };
    /// The box family and distance filters (the raw distances must match exactly, test them apart).
    pub(crate) const NEIGHBOURHOOD: Self = Self { lsb: 2, f16: 0.003, normal_dot: None, flips: 0 };
    /// Gather, warp, Kuwahara, FXAA, OKLab and SH lighting (transcendentals); normals by direction.
    pub(crate) const TRANSCENDENTAL: Self = Self { lsb: 2, f16: 0.003, normal_dot: Some(0.99), flips: 0 };

    /// A hard decision: allow at most `flips` texels (keep it at or below 0.1 % of the texels).
    pub(crate) const fn with_flips(self, flips: usize) -> Self {
        Self { flips, ..self }
    }
}
