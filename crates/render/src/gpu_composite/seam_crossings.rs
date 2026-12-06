use std::sync::Arc;

use texturecraft_compose::{DisplayKind, PaddingMaps};
use texturecraft_core::Channel;

/// The display's padding texels that continue across UV seams, each copied from its source
/// texel after the composite, in the components that pad across seams (`compose::pad_tiles`)
#[derive(Clone, Debug)]
pub(crate) struct SeamCrossings {
    /// (texel, source texel) indices in the set, sorted by texel (`PaddingMaps::crossed`)
    pub(super) pairs: Arc<Vec<(u32, u32)>>,
    /// The set's texels across and down, which the indices count
    pub(super) size: (u32, u32),
    /// The components of each display map ([`DisplayKind::ALL`] order) that take the source's value
    pub(super) components: [wgpu::ColorWrites; DisplayKind::ALL.len()],
    /// The Orm map's red is the source's occlusion channel times the padding texel's own baked
    /// occlusion, which the composite keeps apart for the copy (`SEAM_OCCLUSION_OUTPUT`)
    pub(super) occlusion: bool,
}

impl SeamCrossings {
    /// `(glossiness, mixes_baked_ao, ambient_occlusion)`: whether the Orm map shows 1 - glossiness,
    /// mixes a baked occlusion map into its red, and the set has an occlusion channel to mix
    pub(super) fn new(pairs: Arc<Vec<(u32, u32)>>, size: (u32, u32), (glossiness, mixes_baked_ao, ambient_occlusion): (bool, bool, bool)) -> Self {
        // The CPU multiplies the source's occlusion by the padding texel's own bake, not the source's
        let occlusion = mixes_baked_ao && ambient_occlusion;
        let components = DisplayKind::ALL.map(|kind| {
            let mut shown = shown_channels(kind, glossiness);

            // Without an occlusion channel the red is the padding texel's own bake, which the composite already wrote
            if kind == DisplayKind::Orm && mixes_baked_ao && !ambient_occlusion {
                shown[0] = None;
            }
            let bits = [wgpu::ColorWrites::RED, wgpu::ColorWrites::GREEN, wgpu::ColorWrites::BLUE, wgpu::ColorWrites::ALPHA];
            shown
                .into_iter()
                .zip(bits)
                .filter(|(channel, _)| channel.is_some_and(PaddingMaps::crosses_seams))
                .fold(wgpu::ColorWrites::empty(), |all, (_, bit)| all | bit)
        });
        Self { pairs, size, components, occlusion }
    }

    /// The pairs a display halved `shift` times shows: it shows each 2^shift-th set texel, so only
    /// those padding texels, each as its display texel index with its source's set texel index
    pub(super) fn shown(&self, shift: u32) -> Vec<[u32; 2]> {
        self.shown_pairs(shift).collect()
    }

    /// How many pairs [`Self::shown`] lists, without listing them
    pub(super) fn shown_count(&self, shift: u32) -> usize {
        self.shown_pairs(shift).count()
    }

    fn shown_pairs(&self, shift: u32) -> impl Iterator<Item = [u32; 2]> {
        let width = self.size.0.max(1);
        let display_width = (self.size.0 >> shift).max(1);
        let display_height = (self.size.1 >> shift).max(1);
        let skipped = (1 << shift) - 1;

        // An odd set size leaves a last texel column or row the halved display has no texel for
        self.pairs
            .iter()
            .map(move |&(texel, source)| ((texel % width, texel / width), source))
            .filter(move |&((x, y), _)| x & skipped == 0 && y & skipped == 0 && x >> shift < display_width && y >> shift < display_height)
            .map(move |((x, y), source)| [(y >> shift) * display_width + (x >> shift), source])
    }
}

/// The channel each component of `kind` shows, as `compose::display` packs it; None where it
/// shows something no channel's padding moves (a UV tile's scale)
fn shown_channels(kind: DisplayKind, glossiness: bool) -> [Option<Channel>; 4] {
    use Channel::*;
    match kind {
        DisplayKind::BaseColor => [Some(BaseColor), Some(BaseColor), Some(BaseColor), Some(Opacity)],
        DisplayKind::Orm => [Some(AmbientOcclusion), Some(if glossiness { Glossiness } else { Roughness }), Some(Metallic), Some(SpecularLevel)],
        DisplayKind::Normal => [Some(Normal), Some(Normal), Some(Normal), Some(SheenRoughness)],
        DisplayKind::Height => [Some(Height), Some(Specular), Some(Specular), Some(Specular)],
        DisplayKind::Emissive => [Some(Emissive), Some(Emissive), Some(Emissive), Some(ScatterWeight)],
        DisplayKind::Lobes => [Some(CoatWeight), Some(CoatRoughness), Some(AnisotropyLevel), Some(AnisotropyAngle)],
        DisplayKind::Sheen => [Some(SheenColor), Some(SheenColor), Some(SheenColor), Some(SheenWeight)],
        DisplayKind::Extra => [Some(CoatNormal), Some(CoatNormal), Some(Transmission), None],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A set of odd width has no display texel for its last column or row once the display is halved
    #[test]
    fn a_halved_display_skips_the_texels_past_its_edge() {
        // Texels (0, 0), (128, 0) and (0, 128) of a 129 x 129 set
        let pairs = Arc::new(vec![(0, 5), (128, 6), (128 * 129, 7)]);
        let crossings = SeamCrossings::new(pairs, (129, 129), (false, false, false));

        assert_eq!(crossings.shown(1), vec![[0, 5]], "the display is 64 texels across and down");
        assert_eq!(crossings.shown_count(1), 1);
        assert_eq!(crossings.shown(0).len(), 3, "the full display shows every pair");
    }
}
