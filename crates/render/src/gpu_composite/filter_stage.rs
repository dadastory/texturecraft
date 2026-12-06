use super::{Channel, FIELD_WORDS, MASK_ANCHOR_STAGE, MASK_STAGE, MATERIAL_ANCHOR_STAGE, NeighbourhoodFilter};

#[derive(Clone, Debug)]
pub(super) struct FilterStage {
    pub(super) layer: u32,
    pub(super) preceding: u32,
    pub(super) filter: Option<NeighbourhoodFilter>,
    pub(super) cell: u32,
    pub(super) anchor: Option<(Channel, u32, u32)>,
    /// The operation (index plus one, 0: none) the prepare pass evaluates into the field's sixth
    /// word: an image input's gray (P3) or the layer's own Height (P5, Height To Normal).
    pub(super) input: u32,
    /// How the prepare pass reads `input` ([`super::INPUT_LAYER`], [`super::INPUT_COLOR`]; 0: an input source's gray)
    pub(super) input_kind: u32,
    /// A second input source (operation index plus one, 0: none), read as colour into words
    /// 8..11 (`input2_color_at` in neighbourhood.wgsl): an effect's `effects[2]` on a
    /// neighbourhood operation (P5: Color Match's Input and Image Input both linked).
    pub(super) input2: u32,
    /// The prepare pass reads the set periodically outside it (P4: Blur and Bevel `wrap`), and
    /// the fields of the program may start below zero ([`super::FilterPlan::wraps`]).
    pub(super) wrap: bool,
    /// Evaluated once per update by the whole-set pre-pass ([`super::FilterPlan::whole_set`]) instead
    /// of in every band: a stage with a large reach, or one that needs the whole set.
    pub(super) whole: bool,
    /// How the prepare pass views the content (bits of its `field_layout.w`): [`super::OWN_VIEW`], the
    /// layer's own material read as the channels' defaults (a mask's This Layer of a lit Base
    /// Color), and [`super::NO_FIELDS`], every neighbourhood stage as identity.
    pub(super) view: u32,
    /// The prepare pass's `mask_view` (`FilterPlan::add_lit_mask_views`), zero for most stages
    pub(super) mask_view: [u32; 4],
    /// P8: 0 for a stage of its own; `n` for the stage of the base stage `n` slots before it at a
    /// UV tile atlas's level `n` (a smaller tile scale), whose output the texels of that level's
    /// blocks read instead (`udim_level_slot` in WGSL)
    pub(super) level: u32,
}

impl FilterStage {
    pub(super) fn reach(&self) -> u32 {
        // A level stage runs beside its base stage, which reaches at least as far
        if self.level != 0 {
            return 0;
        }

        self.filter.map_or(0, NeighbourhoodFilter::reach).saturating_add(if self.cell > 1 { self.cell * 2 } else { 0 })
    }

    /// The stack the stage belongs to: its layer operation and whether it filters the mask.
    pub(super) fn stack(&self) -> (u32, bool) {
        (self.layer, self.preceding & MASK_STAGE != 0)
    }

    pub(super) fn anchors(&self) -> bool {
        self.anchor.is_some() || self.preceding & (MATERIAL_ANCHOR_STAGE | MASK_ANCHOR_STAGE) != 0
    }

    /// The kernels' `NeighbourhoodRegion::input` bits for `stage`: the fields carry input words
    /// (1), the stage has an input of its own (2), the fields carry colour words 5..8 (4), the
    /// stage has a second input in words 8..11 (8).
    pub(super) fn input_bits(&self, field_words: u32) -> u32 {
        u32::from(field_words > FIELD_WORDS)
            | (u32::from(self.input != 0) << 1)
            | (u32::from(field_words >= FIELD_WORDS + 3) << 2)
            | (u32::from(self.input2 != 0) << 3)
    }
}
