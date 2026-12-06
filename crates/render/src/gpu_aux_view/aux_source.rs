use std::sync::Arc;

use texturecraft_compose::{BakedMaps, ImageRes};
use texturecraft_core::{BakedMap, BlockScales};

/// What [`crate::Renderer::draw_aux_view`] draws into a texture set's aux texture.
#[derive(Clone, Debug)]
pub enum AuxSource {
    /// One display-encoded RGBA8 color everywhere: a blank view, or a map not baked yet
    Fill([u8; 4]),
    /// A baked map's texels (`components` floats each, `width` texels a row) placed over the
    /// texture set through its block scales, as [`crate::mesh_maps::mesh_map_rgba`] places them
    MeshMap { data: Arc<Vec<f32>>, components: usize, width: u32, block_scales: BlockScales },
    /// An image stretched over the texture set, bilinear (the "Other..." image view)
    Image(Arc<ImageRes>),
    /// An image a color selection reads as its ID mask: each view texel shows the image texel
    /// nearest its texture set texel's centre
    IdMask(Arc<ImageRes>),
}

/// Mid gray: what the mesh-map view shows where a map is not baked (alpha as `mesh_map_rgba` leaves it)
const NOT_BAKED: [u8; 4] = [128; 4];

impl AuxSource {
    /// Baked map `map` of `baked` on a texture set with `block_scales`, mid gray where not baked.
    pub fn mesh_map(baked: Option<&BakedMaps>, map: BakedMap, block_scales: &BlockScales) -> AuxSource {
        let Some((baked, data)) = baked.and_then(|baked| baked.maps.get(&map).map(|data| (baked, data))) else { return AuxSource::Fill(NOT_BAKED) };
        if baked.resolution == 0 || baked.height(map) == 0 {
            return AuxSource::Fill(NOT_BAKED);
        }

        AuxSource::MeshMap { data: data.clone(), components: map.components(), width: baked.resolution, block_scales: block_scales.clone() }
    }

    /// The neutral value of map `m` everywhere (a map not baked yet during a bake), encoded as
    /// [`crate::mesh_maps::neutral_rgba`] encodes it.
    pub fn neutral(map: BakedMap) -> AuxSource {
        let value = map.neutral();
        let [r, g, b] = [0, 1, 2].map(|k| (value[k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        AuxSource::Fill([r, g, b, 255])
    }
}
