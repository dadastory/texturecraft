//! The GPU flatten against the CPU's `compose::flatten_layer` and `compose::flatten_folder`
// Test support: failing loudly is the point
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use texturecraft_compose::PixelStore;
use texturecraft_compose::eval::{FlatMaskTile, FlatTile, flatten_folder, flatten_layer};
use texturecraft_core::{
    BlendMode, Channel, ChannelBlend, CompareOp, CompareSource, Effect, EffectKind, Fill, Filter, HeightMask, Layer, LayerId, LayerKind, Mask, MaskBackground,
    PbrValidate, Project, Source, TextureSet,
};
use texturecraft_texel::{to_u16, to_u16_signed};

use super::{FlattenInputs, flatten_folder as gpu_folder, flatten_layer as gpu_layer};
use crate::gpu_composite::oracle::headless;
use crate::headless::Headless;

mod scene;

use scene::Scene;

/// Texels across the test set
const SIZE: u32 = 128;

/// Most a flattened u16 value may differ from the CPU's: f32 rounding on two devices (1/16384)
const TOLERANCE_LSB: u16 = 4;

/// The channels the test layers lay down: colour, scalar, normal map and signed
const CHANNELS: [Channel; 4] = [Channel::BaseColor, Channel::Roughness, Channel::Normal, Channel::Height];

/// A plane's set with a white fill at the bottom (left out of a layer's flatten, under a folder's)
fn project() -> Project {
    let mut project = Project::new("Flatten", "builtin:plane");
    project.texture_sets.push(TextureSet::new("Plane", 0, SIZE));
    let below = Layer::new(project.alloc_id(), "Below", LayerKind::Fill(fill(Channel::BaseColor, [0.9; 3])), &[Channel::BaseColor, Channel::Roughness]);
    project.insert_layer(0, below, None, false).unwrap();
    project
}

fn fill(channel: Channel, value: [f32; 3]) -> Fill {
    Fill { sources: BTreeMap::from([(channel, Source::Uniform(value))]), ..Default::default() }
}

/// A paint layer of colour, roughness, normal and height strokes, half covered in places, at `place`
fn paint_layer(project: &mut Project, pixels: &mut PixelStore, place: Option<(LayerId, bool)>) -> LayerId {
    let id = project.alloc_id();
    let (above, inside) = place.map_or((None, false), |(layer, inside)| (Some(layer), inside));
    project.insert_layer(0, Layer::new(id, "Paint", LayerKind::Paint, &CHANNELS), above, inside).unwrap();
    for y in 0..SIZE {
        for x in 0..SIZE / 2 + y / 4 {
            let coverage = if x % 3 == 0 { 0.5 } else { 1.0 };
            let ramp = x as f32 / SIZE as f32;
            let color = [ramp * coverage, 0.25 * coverage, (1.0 - ramp) * coverage, coverage].map(to_u16);
            pixels.layer_mut(id, Channel::BaseColor, (SIZE, SIZE)).set(x, y, &color);
            pixels.layer_mut(id, Channel::Roughness, (SIZE, SIZE)).set(x, y, &[to_u16(0.7 * coverage), to_u16(coverage)]);
            let normal = [0.5 + 0.3 * ramp, 0.4, 0.9, 1.0].map(|value| to_u16(value * coverage));
            pixels.layer_mut(id, Channel::Normal, (SIZE, SIZE)).set(x, y, &normal);
            pixels.layer_mut(id, Channel::Height, (SIZE, SIZE)).set(x, y, &[to_u16_signed((ramp - 0.6) * coverage), to_u16(coverage)]);
        }
    }
    id
}

/// A mask darker towards the right: a black mask with a painted ramp
fn ramp_mask(project: &mut Project, pixels: &mut PixelStore, layer: LayerId) {
    let paint = project.alloc_id();
    let mut mask = Mask::new(MaskBackground::Black);
    mask.effects.push(Effect::new(paint, EffectKind::Paint));
    project.layers.get_mut(&layer).unwrap().mask = Some(mask);
    let image = pixels.mask_mut(paint, (SIZE, SIZE));
    for y in 0..SIZE {
        for x in 0..SIZE {
            image.set(x, y, &[to_u16(1.0 - x as f32 / SIZE as f32), u16::MAX]);
        }
    }
}

/// A folder holding a paint layer and a tint fill at 40 % over it, at `place`
fn folder(project: &mut Project, pixels: &mut PixelStore, place: Option<(LayerId, bool)>) -> LayerId {
    let folder = project.alloc_id();
    let (above, inside) = place.map_or((None, false), |(layer, inside)| (Some(layer), inside));
    project.insert_layer(0, Layer::new(folder, "Folder", LayerKind::folder(), &CHANNELS), above, inside).unwrap();
    let paint = paint_layer(project, pixels, Some((folder, true)));
    let mut tint = Layer::new(project.alloc_id(), "Tint", LayerKind::Fill(fill(Channel::BaseColor, [0.2, 0.5, 0.8])), &[Channel::BaseColor]);
    tint.channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Normal, opacity: 0.4 });
    project.insert_layer(0, tint, Some(paint), false).unwrap();
    folder
}

/// The largest difference between the GPU's and the CPU's tiles, after checking they hold the same tiles
fn difference(gpu: &[FlatTile], cpu: &[FlatTile], label: &str) -> u16 {
    let keyed = |tiles: &[FlatTile]| tiles.iter().map(|(channel, tile, data)| ((channel.index(), *tile), data.clone())).collect::<BTreeMap<_, _>>();
    let (keyed_gpu, keyed_cpu) = (keyed(gpu), keyed(cpu));

    // A repeated channel and tile would replace its earlier entry in the map
    assert_eq!((keyed_gpu.len(), keyed_cpu.len()), (gpu.len(), cpu.len()), "{label}: no channel and tile twice");
    assert_eq!(keyed_gpu.keys().collect::<Vec<_>>(), keyed_cpu.keys().collect::<Vec<_>>(), "{label}: the same channels and tiles");
    keyed_gpu.values().zip(keyed_cpu.values()).map(|(gpu, cpu)| max_difference(gpu, cpu, label)).max().unwrap_or(0)
}

fn mask_difference(gpu: &[FlatMaskTile], cpu: &[FlatMaskTile]) -> u16 {
    assert_eq!(gpu.iter().map(|(tile, _)| *tile).collect::<Vec<_>>(), cpu.iter().map(|(tile, _)| *tile).collect::<Vec<_>>(), "the same mask tiles");
    gpu.iter().zip(cpu).map(|((_, gpu), (_, cpu))| max_difference(gpu, cpu, "mask")).max().unwrap_or(0)
}

/// The largest difference between two tile payloads of the same length
fn max_difference(gpu: &[u16], cpu: &[u16], label: &str) -> u16 {
    assert_eq!(gpu.len(), cpu.len(), "{label}: a tile of the same length");
    gpu.iter().zip(cpu).map(|(gpu, cpu)| gpu.abs_diff(*cpu)).max().unwrap_or(0)
}

/// Layer `layer` flattens on the GPU as on the CPU, every channel within the tolerance
fn assert_layer_matches(gpu: &mut Headless, (project, pixels): (&Project, &PixelStore), layer: LayerId, label: &str) {
    let scene = Scene::new();
    let cpu = flatten_layer(&scene.cpu(project, pixels), layer, &scene.tiles).unwrap();
    assert!(!cpu.is_empty(), "{label}: the layer lays something down");
    let flat = gpu_layer((&gpu.device, &gpu.queue), &mut gpu.renderer, &scene.gpu(project, pixels), layer).unwrap_or_else(|reason| panic!("{label}: {reason}"));
    let difference = difference(&flat, &cpu, label);
    eprintln!("{label}: largest difference {difference} of 65535");
    assert!(difference <= TOLERANCE_LSB, "{label} differs by {difference}");
}

/// Folder `folder` flattens on the GPU as on the CPU, its content and its mask within the tolerance
fn assert_folder_matches(gpu: &mut Headless, (project, pixels): (&Project, &PixelStore), folder: LayerId, label: &str) {
    assert_folder_matches_on(&Scene::new(), gpu, (project, pixels), folder, label);
}

/// [`assert_folder_matches`] on `scene`'s mesh
fn assert_folder_matches_on(scene: &Scene, gpu: &mut Headless, (project, pixels): (&Project, &PixelStore), folder: LayerId, label: &str) {
    let (cpu, cpu_mask) = flatten_folder(&scene.cpu(project, pixels), folder, &scene.tiles).unwrap();
    assert!(!cpu.is_empty(), "{label}: the folder lays something down");
    let flattened =
        gpu_folder((&gpu.device, &gpu.queue), &mut gpu.renderer, &scene.gpu(project, pixels), folder).unwrap_or_else(|reason| panic!("{label}: {reason}"));
    let (flat, mask) = flattened.unwrap();
    let (difference, mask) = (difference(&flat, &cpu, label), mask_difference(&mask, &cpu_mask));
    eprintln!("{label}: largest difference {difference}, mask {mask} of 65535");
    assert!(difference <= TOLERANCE_LSB && mask <= TOLERANCE_LSB, "{label} differs by {difference}, its mask by {mask}");
}

/// A masked paint layer at half opacity, of a colour, a scalar, a normal map and a signed channel,
/// flattens on the GPU as on the CPU: its content times its mask, the fill below and its blending left out
#[test]
fn a_masked_paint_layer_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let layer = paint_layer(&mut project, &mut pixels, None);
    ramp_mask(&mut project, &mut pixels, layer);
    project.layers.get_mut(&layer).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });

    assert_layer_matches(&mut gpu, (&project, &pixels), layer, "masked paint layer");
}

/// A fill at its channel's default value lays it down at full coverage, as on the CPU
#[test]
fn a_fill_at_the_channel_default_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let layer = project.alloc_id();
    let default = Layer::new(layer, "Default", LayerKind::Fill(fill(Channel::Roughness, Channel::Roughness.default_value())), &[Channel::Roughness]);
    project.insert_layer(0, default, None, false).unwrap();

    assert_layer_matches(&mut gpu, (&project, &PixelStore::default()), layer, "default fill");
}

/// An instance flattens what it draws, once: its visible source elsewhere in the stack is left out
#[test]
fn an_instance_with_a_visible_source_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let source = paint_layer(&mut project, &mut pixels, None);
    let instance = project.alloc_id();
    project.insert_layer(0, Layer::new(instance, "Instance", LayerKind::Instance { source }, &[]), None, false).unwrap();
    ramp_mask(&mut project, &mut pixels, instance);

    assert_layer_matches(&mut gpu, (&project, &pixels), instance, "instance with a visible source");
}

/// A Multiply fill reading an anchor point on the paint below it flattens over that paint, as on the CPU
#[test]
fn a_layer_reading_an_anchor_point_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let paint = paint_layer(&mut project, &mut pixels, None);
    let anchor = project.alloc_id();
    project.layers.get_mut(&paint).unwrap().content_effects.push(Effect::new(anchor, EffectKind::Anchor));
    let reader = project.alloc_id();
    let sources = BTreeMap::from([(Channel::BaseColor, Source::Anchor { anchor, channel: Channel::BaseColor, ramp: Vec::new() })]);
    let mut layer = Layer::new(reader, "Reader", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor]);
    layer.channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    project.insert_layer(0, layer, Some(paint), false).unwrap();
    ramp_mask(&mut project, &mut pixels, reader);

    assert_layer_matches(&mut gpu, (&project, &pixels), reader, "layer reading an anchor point");
}

/// A dark fill lighting its own material (PBR Validate: a metal only with its own metal at Multiply half opacity
/// over the fill below) flattens over the stack below it, as on the CPU
#[test]
fn a_layer_lighting_its_material_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let metal = Layer::new(project.alloc_id(), "Metal", LayerKind::Fill(fill(Channel::Metallic, [1.0; 3])), &[Channel::Metallic]);
    let metal = project.insert_layer(0, metal, None, false).unwrap();
    let sources = BTreeMap::from([(Channel::BaseColor, Source::Uniform([0.05; 3])), (Channel::Metallic, Source::Uniform([0.3; 3]))]);
    let mut lit = Layer::new(project.alloc_id(), "Lit", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor, Channel::Metallic]);
    lit.channels.insert(Channel::Metallic, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    lit.content_effects.push(Effect::new(project.alloc_id(), EffectKind::Filter(Filter::PbrValidate(PbrValidate::LIBRARY))));
    let layer = project.insert_layer(0, lit, Some(metal), false).unwrap();

    assert_layer_matches(&mut gpu, (&project, &PixelStore::default()), layer, "layer lighting its material");
}

/// A masked folder of a fill at partial opacity over paint flattens on the GPU as on the CPU,
/// over the fill below it, with its mask baked apart
#[test]
fn a_masked_folder_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    ramp_mask(&mut project, &mut pixels, folder);

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "masked folder");
}

/// A folder whose Multiply fills read an anchor point on paint below the folder and one on the
/// paint inside it flattens over that paint with both in reach, the inner one over black and white
/// too, as on the CPU
#[test]
fn a_folder_reading_an_anchor_point_below_it_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let paint = paint_layer(&mut project, &mut pixels, None);
    let anchor = project.alloc_id();
    project.layers.get_mut(&paint).unwrap().content_effects.push(Effect::new(anchor, EffectKind::Anchor));
    let folder = folder(&mut project, &mut pixels, Some((paint, false)));
    let sources = BTreeMap::from([(Channel::BaseColor, Source::Anchor { anchor, channel: Channel::BaseColor, ramp: Vec::new() })]);
    let mut reader = Layer::new(project.alloc_id(), "Reader", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor]);
    reader.channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    let first = project.layers[&folder].children()[0];
    let reader = project.insert_layer(0, reader, Some(first), false).unwrap();
    let inner = project.alloc_id();
    project.layers.get_mut(&first).unwrap().content_effects.push(Effect::new(inner, EffectKind::Anchor));
    let sources = BTreeMap::from([(Channel::BaseColor, Source::Anchor { anchor: inner, channel: Channel::BaseColor, ramp: Vec::new() })]);
    let mut inside = Layer::new(project.alloc_id(), "Inside", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor]);
    inside.channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    project.insert_layer(0, inside, Some(reader), false).unwrap();
    ramp_mask(&mut project, &mut pixels, folder);

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder reading an anchor point");
}

/// A folder holding a paint layer that lights its own material (PBR Validate) flattens on the GPU as
/// on the CPU: over black and white the layer's material reads black and white too
#[test]
fn a_folder_lighting_its_material_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    let paint = project.layers[&folder].children()[0];
    let validate = Effect::new(project.alloc_id(), EffectKind::Filter(Filter::PbrValidate(PbrValidate::LIBRARY)));
    project.layers.get_mut(&paint).unwrap().content_effects.push(validate);

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder lighting its material");
}

/// A masked folder at Multiply half opacity with an instance of it lower in the set flattens over
/// that instance as it draws: with the folder's own blending and mask, as on the CPU
#[test]
fn a_folder_over_an_instance_of_itself_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    ramp_mask(&mut project, &mut pixels, folder);
    project.layers.get_mut(&folder).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    let instance = project.alloc_id();
    project.insert_layer(0, Layer::new(instance, "Instance", LayerKind::Instance { source: folder }, &[]), Some(below), false).unwrap();
    assert_eq!(project.texture_sets[0].stack, vec![below, instance, folder], "the instance draws between the fill and the folder");

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder over an instance of itself");
}

/// A folder inside a masked Multiply folder, with a fill after it, over an instance of that outer
/// folder lower in the set flattens over the instance as it draws (the outer folder's blending,
/// mask and fill kept), as on the CPU
#[test]
fn a_folder_over_an_instance_of_its_outer_folder_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let outer = project.alloc_id();
    project.insert_layer(0, Layer::new(outer, "Outer", LayerKind::folder(), &CHANNELS), Some(below), false).unwrap();
    project.layers.get_mut(&outer).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    ramp_mask(&mut project, &mut pixels, outer);
    let inner = folder(&mut project, &mut pixels, Some((outer, true)));
    let after = Layer::new(project.alloc_id(), "After", LayerKind::Fill(fill(Channel::BaseColor, [0.7, 0.2, 0.1])), &[Channel::BaseColor]);
    project.insert_layer(0, after, Some(inner), false).unwrap();
    let instance = project.alloc_id();
    project.insert_layer(0, Layer::new(instance, "Instance", LayerKind::Instance { source: outer }, &[]), Some(below), false).unwrap();
    assert_eq!(project.texture_sets[0].stack, vec![below, instance, outer], "the instance draws between the fill and the outer folder");

    assert_folder_matches(&mut gpu, (&project, &pixels), inner, "folder over an instance of its outer folder");
}

/// An instance of a masked Multiply folder drawn lower in the same set flattens over that folder
/// as it draws, as on the CPU
#[test]
fn an_instance_over_its_folder_in_the_same_set_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let source = folder(&mut project, &mut pixels, Some((below, false)));
    ramp_mask(&mut project, &mut pixels, source);
    project.layers.get_mut(&source).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    let instance = project.alloc_id();
    project.insert_layer(0, Layer::new(instance, "Instance", LayerKind::Instance { source }, &[]), Some(source), false).unwrap();
    assert_eq!(project.texture_sets[0].stack, vec![below, source, instance], "the folder draws under its instance");

    assert_folder_matches(&mut gpu, (&project, &pixels), instance, "instance over its folder");
}

/// A folder instance drawing through a hidden instance of a masked folder in another set flattens
/// with the blending it draws and the folder's mask once, over another instance through the same
/// hidden instance that keeps the folder's blending, as on the CPU
#[test]
fn an_instance_of_an_instance_of_a_folder_in_another_set_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let source = folder(&mut project, &mut pixels, Some((below, false)));
    project.layers.get_mut(&source).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    ramp_mask(&mut project, &mut pixels, source);
    project.texture_sets[0].stack.retain(|&id| id != source);
    let mut other = TextureSet::new("Other", 0, SIZE);
    other.stack.push(source);
    project.texture_sets.push(other);
    let through = project.alloc_id();
    let mut hidden = Layer::new(through, "Through", LayerKind::Instance { source }, &[]);
    hidden.visible = false;
    project.insert_layer(0, hidden, Some(below), false).unwrap();
    let instance = project.alloc_id();
    project.insert_layer(0, Layer::new(instance, "Instance", LayerKind::Instance { source: through }, &[]), Some(through), false).unwrap();
    let lower = project.alloc_id();
    project.insert_layer(0, Layer::new(lower, "Lower", LayerKind::Instance { source: through }, &[]), Some(below), false).unwrap();
    assert_eq!(project.texture_sets[0].stack, vec![below, lower, through, instance], "the other instance draws below");

    assert_folder_matches(&mut gpu, (&project, &pixels), instance, "instance of an instance");
}

/// A folder inside a folder, over a fill inside the outer one, flattens over everything drawn
/// before it, the outer folder's mask and blending left out
#[test]
fn a_nested_folder_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let outer = project.alloc_id();
    project.insert_layer(0, Layer::new(outer, "Outer", LayerKind::folder(), &CHANNELS), Some(below), false).unwrap();
    let base = Layer::new(project.alloc_id(), "Base", LayerKind::Fill(fill(Channel::BaseColor, [0.1, 0.6, 0.3])), &[Channel::BaseColor]);
    let base = project.insert_layer(0, base, Some(outer), true).unwrap();
    project.layers.get_mut(&outer).unwrap().channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Normal, opacity: 0.5 });
    ramp_mask(&mut project, &mut pixels, outer);
    let inner = folder(&mut project, &mut pixels, Some((base, false)));

    assert_folder_matches(&mut gpu, (&project, &pixels), inner, "nested folder");
}

/// A folder whose first layer has a mask comparing the layers below (the fill's colour above a
/// threshold) flattens over black and white with that stack read restarted at the folder, as on the CPU
#[test]
fn a_folder_whose_first_layer_reads_the_stack_below_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    let first = project.layers[&folder].children()[0];
    let mut mask = Mask::new(MaskBackground::Black);
    let compare = EffectKind::Compare {
        op: CompareOp::GreaterThan,
        value: 0.5,
        tolerance: 0.0,
        left: CompareSource::LayersBelow,
        right: CompareSource::Constant,
        channel: Channel::BaseColor,
        hardness: 1.0,
    };
    mask.effects.push(Effect::new(project.alloc_id(), compare));
    project.layers.get_mut(&first).unwrap().mask = Some(mask);

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder whose first layer reads the stack below");
}

/// A layer under a folder whose mask is switched off but holds an anchor point flattens: nothing is
/// published, so nothing is left out
#[test]
fn a_layer_under_a_folder_with_a_disabled_anchor_mask_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    let paint = project.layers[&folder].children()[0];
    let anchor = project.alloc_id();
    project.layers.get_mut(&paint).unwrap().content_effects.push(Effect::new(anchor, EffectKind::Anchor));
    let mut mask = Mask::new(MaskBackground::White);
    mask.effects.push(Effect::new(project.alloc_id(), EffectKind::Anchor));
    mask.enabled = false;
    project.layers.get_mut(&folder).unwrap().mask = Some(mask);
    let sources = BTreeMap::from([(Channel::BaseColor, Source::Anchor { anchor, channel: Channel::BaseColor, ramp: Vec::new() })]);
    let mut reader = Layer::new(project.alloc_id(), "Reader", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor]);
    reader.channels.insert(Channel::BaseColor, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    let reader = project.insert_layer(0, reader, Some(paint), false).unwrap();

    assert_layer_matches(&mut gpu, (&project, &pixels), reader, "layer under a folder with a disabled anchor mask");
}

/// A folder whose mask publishes an anchor point that a layer in it reads, inside a folder whose mask
/// publishes one that the same layer reads, flattens on the GPU as on the CPU: both masks publish
/// in every probe, neither hides what the folder lays down
#[test]
fn a_folder_reading_anchor_points_of_its_own_and_its_holding_folders_masks_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let outer = folder(&mut project, &mut pixels, Some((below, false)));
    let outer_anchor = anchor_mask(&mut project, &mut pixels, outer);
    let paint = project.layers[&outer].children()[0];
    let folder = folder(&mut project, &mut pixels, Some((paint, false)));
    let anchor = anchor_mask(&mut project, &mut pixels, folder);
    let first = project.layers[&folder].children()[0];
    let reader = anchor_reader(&mut project, (anchor, outer_anchor));
    project.insert_layer(0, reader, Some(first), false).unwrap();

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder reading anchor points of its own and its holding folder's masks");
}

/// A Multiply fill reading an anchor point in a mask of a folder holding it flattens over the stack
/// below it, the mask publishing but hiding nothing, as on the CPU
#[test]
fn a_layer_reading_an_anchor_point_of_a_holding_folders_mask_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let folder = folder(&mut project, &mut pixels, Some((below, false)));
    let anchor = anchor_mask(&mut project, &mut pixels, folder);
    let paint = project.layers[&folder].children()[0];
    let reader = anchor_reader(&mut project, (anchor, anchor));
    let reader = project.insert_layer(0, reader, Some(paint), false).unwrap();

    assert_layer_matches(&mut gpu, (&project, &pixels), reader, "layer reading an anchor point of a holding folder's mask");
}

/// A folder whose mask reads an anchor point below it and compares the layers below flattens on the
/// GPU as on the CPU: the mask reads the stack composited below the folder
#[test]
fn a_folder_whose_mask_reads_the_stack_below_flattens_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let paint = paint_layer(&mut project, &mut pixels, None);
    let anchor = project.alloc_id();
    project.layers.get_mut(&paint).unwrap().content_effects.push(Effect::new(anchor, EffectKind::Anchor));
    let folder = folder(&mut project, &mut pixels, Some((paint, false)));
    let mut mask = Mask::new(MaskBackground::Black);
    let read = EffectKind::Fill {
        source: Source::Anchor { anchor, channel: Channel::BaseColor, ramp: Vec::new() },
        projection: Default::default(),
        sampling: Default::default(),
    };
    mask.effects.push(Effect::new(project.alloc_id(), read));
    let compare = EffectKind::Compare {
        op: CompareOp::GreaterThan,
        value: 0.3,
        tolerance: 0.0,
        left: CompareSource::LayersBelow,
        right: CompareSource::Constant,
        channel: Channel::Roughness,
        hardness: 0.5,
    };
    let mut compare = Effect::new(project.alloc_id(), compare);
    compare.blend = BlendMode::Multiply;
    mask.effects.push(compare);
    project.layers.get_mut(&folder).unwrap().mask = Some(mask);

    assert_folder_matches(&mut gpu, (&project, &pixels), folder, "folder whose mask reads the stack below");
}

/// A masked folder with a geometry part and a height mask, and a folder with only a geometry part,
/// flatten on the GPU as on the CPU on a mesh in two parts: their masks hold their parts
#[test]
fn folders_with_geometry_and_height_parts_flatten_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let scene = Scene::in_two_parts();
    for masked in [true, false] {
        let mut project = project();
        let mut pixels = PixelStore::default();
        let below = project.texture_sets[0].stack[0];
        let folder = folder(&mut project, &mut pixels, Some((below, false)));
        if masked {
            ramp_mask(&mut project, &mut pixels, folder);
            project.layers.get_mut(&folder).unwrap().height_mask = HeightMask { enabled: true, contrast: 8.0, offset: 0.5 };
        }
        project.layers.get_mut(&folder).unwrap().geometry_mask = Some(vec!["Other part".into()]);

        let label = if masked { "masked folder with geometry and height parts" } else { "folder with only a geometry part" };
        let (_, mask) = flatten_folder(&scene.cpu(&project, &pixels), folder, &scene.tiles).unwrap();
        let shown: Vec<u16> = mask.iter().flat_map(|(_, data)| data.as_chunks::<2>().0.iter().filter(|texel| texel[1] > 0).map(|texel| texel[0])).collect();
        assert!(shown.contains(&0) && shown.iter().any(|&value| value > 0), "{label}: the part limits the mask");
        assert_folder_matches_on(&scene, &mut gpu, (&project, &pixels), folder, label);
    }
}

/// A layer reading an anchor point, and a folder whose first layer reads the stack below, in a
/// hidden folder flatten on the GPU as on the CPU: as they draw with the folder shown
#[test]
fn layers_and_folders_in_a_hidden_folder_flatten_on_the_gpu_as_on_the_cpu() {
    let Some(mut gpu) = headless() else { return };
    let mut project = project();
    let mut pixels = PixelStore::default();
    let below = project.texture_sets[0].stack[0];
    let outer = folder(&mut project, &mut pixels, Some((below, false)));
    let paint = project.layers[&outer].children()[0];
    let anchor = project.alloc_id();
    project.layers.get_mut(&paint).unwrap().content_effects.push(Effect::new(anchor, EffectKind::Anchor));
    let reader = anchor_reader(&mut project, (anchor, anchor));
    let reader = project.insert_layer(0, reader, Some(paint), false).unwrap();
    let inner = folder(&mut project, &mut pixels, Some((reader, false)));
    let first = project.layers[&inner].children()[0];
    let mut mask = Mask::new(MaskBackground::Black);
    let compare = EffectKind::Compare {
        op: CompareOp::GreaterThan,
        value: 0.5,
        tolerance: 0.0,
        left: CompareSource::LayersBelow,
        right: CompareSource::Constant,
        channel: Channel::BaseColor,
        hardness: 1.0,
    };
    mask.effects.push(Effect::new(project.alloc_id(), compare));
    project.layers.get_mut(&first).unwrap().mask = Some(mask);
    project.layers.get_mut(&outer).unwrap().visible = false;

    assert_layer_matches(&mut gpu, (&project, &pixels), reader, "layer reading an anchor point in a hidden folder");
    assert_folder_matches(&mut gpu, (&project, &pixels), inner, "folder reading the stack below in a hidden folder");
}

/// A white mask on `layer` with a painted ramp over it and an anchor point after the ramp: the anchor's id
fn anchor_mask(project: &mut Project, pixels: &mut PixelStore, layer: LayerId) -> LayerId {
    ramp_mask(project, pixels, layer);
    let anchor = project.alloc_id();
    let mask = project.layers.get_mut(&layer).unwrap().mask.as_mut().unwrap();
    mask.effects.push(Effect::new(anchor, EffectKind::Anchor));
    anchor
}

/// A fill at Multiply half opacity reading anchor point `colour` in its colour and `rough` in its roughness
fn anchor_reader(project: &mut Project, (colour, rough): (LayerId, LayerId)) -> Layer {
    let sources = BTreeMap::from([
        (Channel::BaseColor, Source::Anchor { anchor: colour, channel: Channel::BaseColor, ramp: Vec::new() }),
        (Channel::Roughness, Source::Anchor { anchor: rough, channel: Channel::Roughness, ramp: Vec::new() }),
    ]);
    let mut reader = Layer::new(project.alloc_id(), "Reader", LayerKind::Fill(Fill { sources, ..Fill::default() }), &[Channel::BaseColor, Channel::Roughness]);
    for channel in [Channel::BaseColor, Channel::Roughness] {
        reader.channels.insert(channel, ChannelBlend { mode: BlendMode::Multiply, opacity: 0.5 });
    }
    reader
}
