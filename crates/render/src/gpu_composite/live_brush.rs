use super::{BTreeMap, Channel, GpuStencil, LayerId, LiveBrushTarget};

/// The active stroke's GPU alpha, sampled in the corresponding paint layer or mask effect.
#[derive(Clone)]
pub struct LiveBrush {
    pub target: LiveBrushTarget,
    pub opacity: f32,
    /// The Eraser: the stroke scales the target's paint and coverage down. A layer target then
    /// lists the channels the commit erases, with unused values.
    pub erase: bool,
    pub alpha: wgpu::TextureView,
    /// Supplies opacity modulation and Base Color for a projection stroke.
    pub stencil: Option<GpuStencil>,
    /// A clone or smudge stroke paints the values it carries on the device instead of the
    /// target's values or gray; a mask's under `MASK_CHANNEL`.
    pub carried: Option<LiveCarried>,
}

mod live_carried;
pub use live_carried::LiveCarried;

mod carried_slot;
pub use carried_slot::CarriedSlot;

/// `CarriedSlot::descriptor`'s bit for a channel's own alpha (composite.wgsl `CARRIED_ALPHA`)
pub(super) const CARRIED_ALPHA: u32 = 1 << 16;

impl LiveBrush {
    pub(super) fn validate(&self, size: (u32, u32)) -> Result<(), &'static str> {
        let alpha = self.alpha.texture();
        if (alpha.width(), alpha.height()) != size || alpha.format() != wgpu::TextureFormat::R16Uint {
            return Err("The live brush alpha does not match the texture set.");
        }

        let valid = match &self.target {
            LiveBrushTarget::Layer { values, .. } => values.values().flatten().all(|v| v.is_finite()),
            LiveBrushTarget::Mask { value, .. } => value.is_finite(),
        };
        let fits = |view: &wgpu::TextureView, layer: u32| {
            let texture = view.texture();
            (texture.width(), texture.height()) == size && layer < texture.depth_or_array_layers()
        };

        // The descriptor reserves 2 component bits, 12 value-layer bits and 15 scalar-alpha-layer bits
        let carried_fits = self.carried.as_ref().is_none_or(|carried| {
            carried.channels.iter().all(|(channel, slot)| {
                let values = if slot.color { &carried.colors } else { &carried.scalars };
                slot.color == (channel.components() == 3)
                    && slot.component < 4
                    && slot.layer < 1 << 12
                    && fits(values, slot.layer)
                    && slot.alpha.is_none_or(|layer| layer < 1 << 15 && fits(&carried.scalars, layer))
            })
        });
        if !carried_fits {
            return Err("The live clone values do not match the texture set.");
        }

        if !valid || !self.opacity.is_finite() {
            return Err("The live brush has invalid paint values.");
        }

        Ok(())
    }

    /// Where the live compositor reads the carried values of `channel`
    pub(super) fn carried_slot(&self, channel: Channel) -> Option<CarriedSlot> {
        self.carried.as_ref()?.channels.get(&channel).copied()
    }

    /// The live paint of `channel` on paint layer or content paint effect `id`: its value, the
    /// stroke opacity and whether it erases.
    pub(super) fn value_for_layer(&self, id: LayerId, channel: Channel) -> Option<([f32; 3], f32, bool)> {
        let LiveBrushTarget::Layer { layer, values } = &self.target else { return None };
        if *layer != id {
            return None;
        }

        values.get(&channel).map(|&value| (value, self.opacity.clamp(0.0, 1.0), self.erase))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::Headless;

    /// A carried value or alpha layer its bound map does not have is refused (the shader would
    /// load a layer that does not exist); one it has is accepted
    #[test]
    fn carried_layers_must_exist_in_their_maps() {
        let Some(gpu) = Headless::for_required_tests() else { return };
        let texture = |side, layers, format| {
            let size = wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers };
            let usage = wgpu::TextureUsages::TEXTURE_BINDING;
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("tc_live_brush_test"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let brush = |channel: Channel, scalar_layers, layer, alpha| LiveBrush {
            target: LiveBrushTarget::Mask { effect: LayerId(1), value: 1.0, image: None },
            opacity: 1.0,
            erase: false,
            alpha: texture(4, 1, wgpu::TextureFormat::R16Uint).create_view(&Default::default()),
            stencil: None,
            carried: Some(LiveCarried::new(
                &texture(4, scalar_layers, wgpu::TextureFormat::R16Uint),
                &texture(1, 1, wgpu::TextureFormat::Rgba16Uint),
                [0; 2],
                BTreeMap::from([(channel, CarriedSlot { color: channel.components() == 3, layer, component: 0, alpha })]),
            )),
        };

        assert!(brush(Channel::Roughness, 1, 0, Some(1)).validate((4, 4)).is_err(), "alpha layer 1 of a one-layer map");
        assert!(brush(Channel::Roughness, 1, 1, None).validate((4, 4)).is_err(), "value layer 1 of a one-layer map");
        assert!(brush(Channel::Roughness, 2, 1, Some(1)).validate((4, 4)).is_ok(), "layers 1 of a two-layer map");
        assert!(brush(Channel::BaseColor, 1, 0, None).validate((4, 4)).is_err(), "a channel cannot sample a one-texel placeholder as a full atlas");
    }
}
