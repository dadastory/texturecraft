use std::collections::HashMap;

// Small blocks keep adjacent dab samples together while limiting waste along thin strokes
const BLOCK_EDGE: u32 = 4;
const BLOCK_AREA: usize = (BLOCK_EDGE * BLOCK_EDGE) as usize;

// Stencil factors lie in the closed interval from zero to one
const EMPTY: [f32; 4] = [0.0, 0.0, 0.0, -1.0];

/// Projected paint that differs from the UV owner's stencil, indexed by destination texel.
#[derive(Clone, Debug, Default)]
pub struct StencilSamples {
    blocks: HashMap<(u32, u32), Box<[[f32; 4]; BLOCK_AREA]>>,
}

impl StencilSamples {
    pub fn get(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        let (block, offset) = address(x, y);
        let sample = self.blocks.get(&block)?[offset];
        (sample[3] >= 0.0).then_some(sample)
    }

    /// An owner only needs storage if an earlier dab painted this texel from another surface.
    pub fn update(&mut self, x: u32, y: u32, owner: bool, blend: impl FnOnce(Option<[f32; 4]>) -> [f32; 4]) {
        let (block, offset) = address(x, y);
        let samples = if owner {
            let Some(samples) = self.blocks.get_mut(&block) else { return };
            samples
        } else {
            self.blocks.entry(block).or_insert_with(|| Box::new([EMPTY; BLOCK_AREA]))
        };
        let previous = samples[offset];
        if !owner || previous[3] >= 0.0 {
            samples[offset] = blend((previous[3] >= 0.0).then_some(previous));
        }
    }
}

fn address(x: u32, y: u32) -> ((u32, u32), usize) {
    ((x / BLOCK_EDGE, y / BLOCK_EDGE), ((y % BLOCK_EDGE) * BLOCK_EDGE + x % BLOCK_EDGE) as usize)
}
