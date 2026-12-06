use std::collections::BTreeMap;

use texturecraft_core::Channel;
use texturecraft_texel::{TileImage, from_u16, to_u16};

use super::{StampBlending, get, put};

/// One stamp's destination texels and their sampled values in texel-major, channel-minor order.
/// Layer pickups carry alpha in the same order as the values.
pub(super) struct PickupReads<'a> {
    pub(super) texels: &'a [(u32, u32, f32)],
    pub(super) values: &'a [[f32; 3]],
    pub(super) alphas: Option<&'a [f32]>,
}

impl PickupReads<'_> {
    pub(super) fn deposit(
        &self,
        mut alpha: Option<&mut TileImage>,
        alphas: &mut BTreeMap<Channel, TileImage>,
        values: &mut BTreeMap<Channel, TileImage>,
        blending: StampBlending,
    ) {
        // Lower bound when normalizing a nearly transparent pickup
        const MIN_BLEND_WEIGHT: f32 = 1e-6;

        let channel_count = values.len();
        for (texel_index, &(x, y, coverage)) in self.texels.iter().enumerate() {
            let shared_weights = alpha.as_ref().map_or((0.0, 0.0), |image| blending.weights(from_u16(image.get(x, y)[0]), coverage));

            for (channel_index, (channel, image)) in values.iter_mut().enumerate() {
                let index = texel_index * channel_count + channel_index;
                let Some(source) = self.values.get(index) else { continue };

                let (weights, channel_alpha) = if let Some(channel_coverages) = self.alphas {
                    let Some(channel_alpha) = alphas.get_mut(channel) else { continue };
                    let stamp_coverage = channel_coverages.get(index).copied().unwrap_or_default();
                    let old_coverage = from_u16(channel_alpha.get(x, y)[0]);
                    (blending.weights(old_coverage, stamp_coverage), Some(channel_alpha))
                } else {
                    (shared_weights, None)
                };
                let (previous, stamp) = weights;
                if stamp <= 0.0 {
                    continue;
                }

                let weight = previous + stamp;
                let denominator = weight.max(MIN_BLEND_WEIGHT);
                let destination = get(image, *channel, x, y);
                put(image, *channel, x, y, std::array::from_fn(|component| (source[component] * stamp + destination[component] * previous) / denominator));
                if let Some(channel_alpha) = channel_alpha {
                    channel_alpha.set(x, y, &[to_u16(weight)]);
                }
            }

            if let Some(alpha) = &mut alpha {
                let (previous, stamp) = shared_weights;
                alpha.set(x, y, &[to_u16(previous + stamp)]);
            }
        }
    }
}
