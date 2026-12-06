//! Small previews of one layer's content, one mask, or one effect stage, computed without
//! touching the main composite.
//!
//! Every thumbnail is the ordinary compositor run on a *cut* copy of the project: only the
//! requested layer is drawn, forced visible at Normal / 100 %, and
//! the layer's effect list is truncated after the effect being previewed. The evaluator is the
//! same code the viewport uses (just on a small G-buffer), so a thumbnail always agrees with
//! what the stack really computes. Nothing here mutates the caller's project.

use std::collections::BTreeSet;

use texturecraft_core::{BlendMode, Channel, ChannelBlend, ChannelKind, LayerId, Project};
use texturecraft_texel::{TILE, from_u16, from_u16_signed, linear_to_srgb};

use crate::eval::{Composite, FlatTile, Inputs, all_tiles, flatten_layer, mask_image};

/// Edge length (texels) the thumbnails are computed at.
pub const THUMB_TEXELS: u32 = 64;

/// What a thumbnail shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThumbTarget {
    /// The content of a layer (content effects included, mask ignored) in `channel`.
    Content { layer: LayerId, channel: Channel },
    /// The mask of a layer (an instance without its own mask shows its source's).
    Mask { layer: LayerId },
    /// The result up to and including `effect`, in the layer's content (`channel`) or in its
    /// mask (the channel is ignored). An effect that is hidden shows the bypassed result.
    Stage { effect: LayerId, channel: Channel },
}

impl ThumbTarget {
    /// Whether a pixel edit can reach the layer drawn by this picture. A picture
    /// drawing the surrounding stack also depends on its anchors and compare inputs.
    pub fn reads_paint(self, project: &Project, content: &BTreeSet<LayerId>, masks: &BTreeSet<LayerId>) -> bool {
        let root = match self {
            Self::Content { layer, .. } | Self::Mask { layer } => layer,
            Self::Stage { effect, .. } => {
                let Some((owner, _)) = project.effect(effect) else { return true };
                owner
            }
        };
        let tree = project.render_tree(&[root]);
        if !tree.is_disjoint(content) || reads_surrounding_stack(project, &tree) {
            return true;
        }

        // content_plan clears the root and source masks, but a folder still draws its children with theirs
        let content_only = matches!(self, Self::Content { .. });
        let owner = project.content_layer(root).map(|layer| layer.id);
        tree.intersection(masks).any(|&id| !(content_only && (id == root || Some(id) == owner)))
    }
}

fn reads_surrounding_stack(project: &Project, tree: &BTreeSet<LayerId>) -> bool {
    tree.iter().any(|id| crate::eval::reads_stack(project, *id))
}

/// An 8-bit RGBA thumbnail (straight alpha). Alpha is 0 where the mesh does not cover the
/// texture and, for a paint or fill layer's content, where the layer has nothing; the view
/// paints its own background there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

mod thumb_output;
pub use thumb_output::ThumbOutput;

mod thumb_plan;
pub use thumb_plan::ThumbPlan;

/// The thumbnail of `target`, computed at `inp.gbuf`'s size, which must be square (use a
/// [`THUMB_TEXELS`] G-buffer; None otherwise). None for an unknown layer or effect, a layer without that channel, or a
/// mask that does not exist.
pub fn render(inp: &Inputs, target: ThumbTarget) -> Option<ThumbImage> {
    if inp.gbuf.width != inp.gbuf.height {
        return None;
    }

    ThumbPlan::new(inp.project, inp.ts, target)?.render(inp)
}

/// Force the requested layer visible, retaining the stack needed by anchor readers.
fn solo(project: &Project, texture_set: usize, id: LayerId, channel: Option<Channel>) -> Option<Project> {
    let mut cut = project.clone();

    // Ordinary previews need no neighbouring layers or their filter allocations
    if !reads_surrounding_stack(project, &project.render_tree(&[id])) {
        cut.texture_sets.get_mut(texture_set)?.stack = vec![id];
    }

    cut.layers.get_mut(&id)?.visible = true;
    if let Some(channel) = channel {
        // Instances inherit channels from their source
        let owner = cut.content_layer(id)?.id;
        *cut.layers.get_mut(&owner)?.channels.get_mut(&channel)? = ChannelBlend { mode: BlendMode::Normal, opacity: 1.0 };
    }

    Some(cut)
}

/// Keep the effects of `list` up to and including `last`.
fn truncate_after(list: &mut Vec<texturecraft_core::Effect>, last: LayerId) -> bool {
    match list.iter().position(|e| e.id == last) {
        Some(k) => {
            list.truncate(k + 1);
            true
        }
        None => false,
    }
}

fn content_plan(project: &Project, texture_set: usize, layer: LayerId, channel: Channel, through_effect: Option<LayerId>) -> Option<ThumbPlan> {
    let set = project.texture_set(texture_set).ok()?;
    if !set.channel_list().contains(&channel) {
        return None;
    }

    // An instance draws its source's effects
    let mut cut = solo(project, texture_set, layer, Some(channel))?;
    let owner = cut.content_layer(layer)?.id;
    for id in [layer, owner] {
        let content = cut.layers.get_mut(&id)?;
        content.mask = None;
        content.visible = true;
    }

    if let Some(effect) = through_effect
        && !truncate_after(&mut cut.layers.get_mut(&owner)?.content_effects, effect)
    {
        return None;
    }

    // Paint and fill previews retain coverage; folders composite over channel defaults
    let output = if cut.layers.get(&owner)?.is_group() { ThumbOutput::Composite(channel) } else { ThumbOutput::Flat(channel) };
    Some(ThumbPlan { project: cut, layer, output })
}

/// Encode the flattened (premultiplied value, coverage) tiles of `channel`: alpha is coverage.
fn encode_flat(flat: &[FlatTile], channel: Channel, w: u32, h: u32) -> ThumbImage {
    let mut rgba = vec![0u8; (w * h) as usize * 4];
    let comps = channel.components();
    let signed = channel.kind() == ChannelKind::Signed;
    for (c, (tx, ty), buf) in flat {
        if *c != channel {
            continue;
        }

        for (o, px) in buf.chunks_exact(comps + 1).enumerate() {
            let (x, y) = (tx * TILE + o as u32 % TILE, ty * TILE + o as u32 / TILE);
            let a = px.get(comps).map_or(0.0, |v| from_u16(*v));
            if x >= w || y >= h || a <= 0.0 {
                continue;
            }

            let mut v = [0.0f32; 3];
            for (k, slot) in v.iter_mut().enumerate() {
                let raw = px.get(k.min(comps - 1)).copied().unwrap_or(0);
                *slot = if signed { from_u16_signed(raw) } else { from_u16(raw) } / a;
            }
            let p = display(channel, v);
            let i = ((y * w + x) * 4) as usize;
            if let Some(d) = rgba.get_mut(i..i + 4) {
                d.copy_from_slice(&[p[0], p[1], p[2], to_byte(a)]);
            }
        }
    }
    ThumbImage { width: w, height: h, rgba }
}

/// A channel value as display bytes: colors linear → sRGB, signed values with 0 at mid gray,
/// normal maps and scalars as stored.
fn display(channel: Channel, v: [f32; 3]) -> [u8; 3] {
    match channel.kind() {
        ChannelKind::Color => v.map(|c| to_byte(linear_to_srgb(c.clamp(0.0, 1.0)))),
        ChannelKind::Signed => v.map(|c| to_byte(c * 0.5 + 0.5)),
        ChannelKind::Scalar | ChannelKind::NormalMap => v.map(to_byte),
    }
}

fn mask_plan(project: &Project, texture_set: usize, layer: LayerId, through_effect: Option<LayerId>) -> Option<ThumbPlan> {
    let mut cut = solo(project, texture_set, layer, None)?;
    let owner = cut.mask_owner(layer);
    let mask = cut.layers.get_mut(&owner)?.mask.as_mut()?;
    mask.enabled = true;
    if let Some(effect) = through_effect
        && !truncate_after(&mut mask.effects, effect)
    {
        return None;
    }

    Some(ThumbPlan { project: cut, layer, output: ThumbOutput::Mask(layer) })
}

/// The gray mask of `layer` in the cut project of `inputs`
fn mask(inputs: &Inputs, layer: LayerId) -> Option<ThumbImage> {
    let (width, height) = (inputs.gbuf.width, inputs.gbuf.height);
    let gray = mask_image(inputs, layer, width)?;
    let mut rgba = Vec::with_capacity((width * height) as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let offset = (y * width + x) as usize;
            let value = gray.get(offset).copied().unwrap_or(0);
            rgba.extend_from_slice(&[value, value, value, if inputs.gbuf.covered(offset) { 255 } else { 0 }]);
        }
    }

    Some(ThumbImage { width, height, rgba })
}

/// Encode the composited `channel` for display: colors linear → sRGB, signed values 0 → mid
/// gray, normal maps and scalars as stored (data channels raw).
fn encode_channel(comp: &Composite, channel: Channel, inp: &Inputs) -> ThumbImage {
    let (w, h) = (comp.resolution, comp.height);
    let mut rgba = Vec::with_capacity((w * h) as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let v = comp.value(channel, x, y);
            let px = display(channel, v);
            let covered = inp.gbuf.covered((y * w + x) as usize);
            rgba.extend_from_slice(&[px[0], px[1], px[2], if covered { 255 } else { 0 }]);
        }
    }
    ThumbImage { width: w, height: h, rgba }
}

fn to_byte(v: f32) -> u8 {
    if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8 } else { 0 }
}
