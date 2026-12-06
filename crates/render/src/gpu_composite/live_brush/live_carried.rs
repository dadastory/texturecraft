use super::{BTreeMap, CarriedSlot, Channel};

/// Where a clone's or smudge's carried values live on the device: the compositor reads them at
/// each texel plus `offset` wherever the stroke has alpha (no readback while the stroke paints).
#[derive(Clone, Debug)]
pub struct LiveCarried {
    /// Scalar channels: R16 layers (smudge) or four channels per RGBA16 layer (clone source).
    /// Always a view of every layer of its texture (`LiveCarried::new`), so the layer checks in
    /// `LiveBrush::validate` match what the shader can load.
    pub(in super::super) scalars: wgpu::TextureView,
    /// Channels of three components, one RGBA16 layer each (a view of every layer, as above)
    pub(in super::super) colors: wgpu::TextureView,
    /// The clone offset in texels (zero for a smudge)
    pub offset: [i32; 2],
    /// Per carried channel: in the color layers, its layer and its component
    pub channels: BTreeMap<Channel, CarriedSlot>,
}

impl LiveCarried {
    /// The carried values in `scalars` and `colors`, read through views of all their layers
    pub fn new(scalars: &wgpu::Texture, colors: &wgpu::Texture, offset: [i32; 2], channels: BTreeMap<Channel, CarriedSlot>) -> Self {
        let all_layers = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
        };
        Self { scalars: all_layers(scalars), colors: all_layers(colors), offset, channels }
    }
}
