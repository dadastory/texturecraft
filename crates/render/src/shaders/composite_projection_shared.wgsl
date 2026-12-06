// P1's constants that material_image.wgsl and composite_patterns.wgsl read too, compiled before the full file and its stub alike

// Operation.ext.y: how the fill samples its images (FLAG_* in gpu_composite_projection.rs)
const P1_NEAREST: u32 = 2u;
const P1_HQ: u32 = 4u;
const P1_CLAMP_U: u32 = 8u;
const P1_CLAMP_V: u32 = 16u;

// An image descriptor's flag: its halved levels follow its planes (gpu_tile_pattern.rs append_rgba)
const P1_IMAGE_LEVELS: u32 = 512u;

// Operation.procedural.w of P1's reads: up to three weighed pattern points already placed
const P1_PLANES_PROJECTION: u32 = 18u;

// Operation.ids.w of an image read that returns the image's alpha in every component
const P1_ALPHA_KIND: u32 = 16u;
