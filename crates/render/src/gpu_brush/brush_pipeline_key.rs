use super::{BrushAlpha, BrushSettings, IMAGE_ALPHA_KIND, LIBRARY_ALPHA_KIND};

/// The GPU brush specialization selected by the tip, UV layout and tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrushPipelineKey {
    pub(super) alpha_kind: u32,
    pub(super) shared_surfaces: bool,
    pub(super) smudge: bool,
}

impl BrushPipelineKey {
    /// An available project image takes precedence over a library or built-in tip. Clone uses
    /// the paint kernel with a runtime pickup source, while smudge needs additional passes.
    pub fn from_settings(settings: &BrushSettings, image_available: bool, shared_surfaces: bool, smudge: bool) -> Self {
        let alpha_kind = if image_available {
            IMAGE_ALPHA_KIND
        } else if settings.library_alpha().is_some() {
            LIBRARY_ALPHA_KIND
        } else {
            match settings.alpha {
                BrushAlpha::Round => 0,
                BrushAlpha::Square => 1,
                BrushAlpha::Spray => 2,
                BrushAlpha::Grunge => 3,
                BrushAlpha::Cloud => 4,
                BrushAlpha::Star => 5,
                BrushAlpha::Streaks => 6,
            }
        };
        Self { alpha_kind, shared_surfaces, smudge }
    }

    /// The kernels a stroke with these settings can start in the 3D and the 2D view, each with
    /// whether a shown view uses it (`shown`: the 3D and the 2D view), so it compiles at interactive
    /// priority while a hidden view's kernel waits behind other work. On shared UVs a 2D-view stroke
    /// without a stencil (`uv_stencil` false) samples only UV coverage, so it uses the kernel
    /// without shared surfaces as well.
    pub fn for_views(
        settings: &BrushSettings,
        image_available: bool,
        shared_surfaces: bool,
        smudge: bool,
        uv_stencil: bool,
        (shown_3d, shown_2d): (bool, bool),
    ) -> Vec<(Self, bool)> {
        let full = Self::from_settings(settings, image_available, shared_surfaces, smudge);
        if !shared_surfaces || uv_stencil {
            return vec![(full, true)];
        }
        vec![(full, shown_3d), (Self::from_settings(settings, image_available, false, smudge), shown_2d)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_uvs_also_prepare_the_coverage_only_2d_kernel_unless_a_stencil_paints_there() {
        let settings = BrushSettings::default();
        let unshared = BrushPipelineKey::from_settings(&settings, false, false, false);
        let shared = BrushPipelineKey::from_settings(&settings, false, true, false);
        assert_eq!(BrushPipelineKey::for_views(&settings, false, true, false, false, (true, true)), [(shared, true), (unshared, true)]);
        assert_eq!(BrushPipelineKey::for_views(&settings, false, true, false, true, (true, true)).len(), 1, "a projection keeps its stencil in 2D");
        assert_eq!(BrushPipelineKey::for_views(&settings, false, false, false, false, (true, false)), [(unshared, true)], "one kernel serves both views");

        // Only the shown view's kernel compiles at interactive priority
        assert_eq!(BrushPipelineKey::for_views(&settings, false, true, false, false, (true, false)), [(shared, true), (unshared, false)]);
        assert_eq!(BrushPipelineKey::for_views(&settings, false, true, false, false, (false, true)), [(shared, false), (unshared, true)]);
    }
}
