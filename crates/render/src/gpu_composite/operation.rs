use super::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Operation {
    // Destination, source kind, noise seed, invert
    pub(super) ids: [u32; 4],
    // RGB low and layer weight
    pub(super) low: [f32; 4],
    pub(super) high: [f32; 4],
    // UV rotation and scale, or the pigment source in W for live paint (1: brush, 2: stencil)
    pub(super) projection: [f32; 4],
    // UV offset XY, procedural scale and contrast, live-brush values and opacity, or curvature weights and mode in XY
    pub(super) uv: [f32; 4],
    pub(super) balance: [f32; 4],
    // Offsets and counts of the mask and content effects
    pub(super) effects: [u32; 4],
    // Sampling resolution, color-ramp offset and count, projection selector
    pub(super) procedural: [u32; 4],
    // First content field, content has fields, mask has fields, content can add coverage
    pub(super) spatial: [u32; 4],
    // Geometry row and height operation precede the float-encoded mask contrast and offset
    pub(super) constraints: [u32; 4],
    // Package words encode the side-table offset and projection, filter and UV-tile flags
    pub(super) ext: [u32; 4],
}
