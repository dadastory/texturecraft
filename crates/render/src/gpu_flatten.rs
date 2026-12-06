//! Flatten a layer or a folder on the GPU. The compositor's capture programs
//! ([`FlattenCapture`]) give, per channel, what the CPU's `compose::flatten_layer` and
//! `compose::flatten_folder` work out per texel. An error is what the flatten reports: the CPU
//! flattens only where [`available`] says there is no usable GPU.

use texturecraft_compose::FlattenFolderError;
use texturecraft_compose::eval::{FlatMaskTile, FlatTile, FlattenedFolder, folder_texel, lights_material};
use texturecraft_core::{BlendMode, Channel, ChannelKind, Layer, LayerId, Project};
use texturecraft_geom::NO_TRI;
use texturecraft_texel::{TILE, TILE_AREA, to_u16, to_u16_signed};

use crate::Renderer;
use crate::gpu_composite::{CompositeProgram, FlattenCapture, channel_slot};

mod flatten_inputs;
mod flatten_probe;
mod probe_stack;

use flatten_probe::FlattenProbe;

pub use flatten_inputs::FlattenInputs;

/// The device and queue a flatten runs on
type Gpu<'a> = (&'a wgpu::Device, &'a wgpu::Queue);

/// Whether `device` can flatten at all (not in a browser, nor on an adapter the compositor refuses)
pub fn available(device: &wgpu::Device) -> bool {
    !cfg!(target_arch = "wasm32") && crate::gpu_composite::GpuCompositor::supports(device)
}

/// Rows of capture output held on the GPU and read back at once
const BAND_ROWS: u32 = 8 * TILE;

/// Layer `layer` alone (its content times its mask) as premultiplied (value, coverage) tiles per
/// channel, as `compose::flatten_layer` gives them. A layer reading anchor points or the stack
/// below it, or lighting its own material, draws over the stack below it, which composites as usual
/// so its anchor points and material reach it; any other layer draws alone.
pub fn flatten_layer(gpu: Gpu<'_>, renderer: &mut Renderer, inputs: &FlattenInputs<'_>, layer: LayerId) -> Result<Vec<FlatTile>, String> {
    let project = inputs.project;
    let content = project.content_layer(layer).ok_or("The layer's source is missing.")?;
    if content.is_group() {
        return Err("A folder is not a layer to flatten alone.".into());
    }

    let owners = [layer, project.mask_owner(layer), content.id];
    let over_stack = owners.iter().filter_map(|id| project.layers.get(id)).any(|owner| owner.reads_stack() || lights_material_of(owner));
    let mut shown = Vec::new();
    if over_stack {
        shown.extend(project.walk(inputs.ts).iter().map(|&(id, _)| id).take_while(|&id| id != layer));
    }
    shown.push(layer);

    let set = project.texture_set(inputs.ts).map_err(|error| error.to_string())?;
    let channels = drawn_channels(content, &set.channel_list());
    let tile_bands = bands(inputs);

    // Preserve other channels' blending when evaluating this channel against the stack
    let mut flat = Vec::new();
    let mut shared = None;
    for channel in channels.iter().copied() {
        let mut own;
        let (program, from) = if over_stack {
            let alone = FlattenProbe::new(project, inputs.ts, layer, &shown, (content.id, &[channel]), false)?;
            own = alone.compile(inputs)?;
            let drawn = alone.drawn.filter(|&drawn| own.has_draw(drawn)).ok_or("The layer's draw is missing from its program.")?;

            // A layer drawing nothing in this channel lays nothing down
            let Some(from) = own.draw_start(drawn) else { continue };
            (&mut own, Some(from))
        } else {
            if shared.is_none() {
                shared = Some(FlattenProbe::new(project, inputs.ts, layer, &shown, (content.id, &channels), false)?.compile(inputs)?);
            }
            (shared.as_mut().ok_or("The layer's program is missing.")?, None)
        };
        program.set_capture(FlattenCapture { slot: channel_slot(channel), alone: true, from, ..FlattenCapture::default() });
        for (rows, tiles) in &tile_bands {
            let values = renderer.capture_on_gpu(gpu.0, gpu.1, (inputs.ts, set.size()), rows.clone(), program)?;
            flat.extend(tiles.iter().filter_map(|&tile| layer_tile(inputs, channel, (&values, rows.start), tile)));
        }
    }
    Ok(flat)
}

/// Folder `folder` (or folder instance) as `compose::flatten_folder` gives it: what its layers lay
/// down over the stack below, per channel, and its mask. A folder whose layers read anchor points
/// or the stack draws over the stack below with every slot started again where it draws. The
/// probes draw the folders holding it, and the folder itself, whole: their masks publish their
/// anchor points but hide nothing. The folder's mask (with its geometry and height parts) comes
/// from a probe that stops where the folder's group opens, over the stack composited below it.
pub fn flatten_folder(
    gpu: Gpu<'_>,
    renderer: &mut Renderer,
    inputs: &FlattenInputs<'_>,
    folder: LayerId,
) -> Result<Result<FlattenedFolder, FlattenFolderError>, String> {
    let project = inputs.project;
    let Some(drawn) = project.content_layer(folder).filter(|drawn| drawn.is_group()) else { return Ok(Err(FlattenFolderError::NotAFolder)) };
    if project.locate(folder).is_none_or(|(ts, _, _)| ts != inputs.ts) {
        return Err("The folder is not in the texture set.".into());
    }

    let own = project.layers.get(&folder).ok_or("The folder is missing.")?;
    let mask_owner = project.layers.get(&project.mask_owner(folder)).ok_or("The folder's mask owner is missing.")?;
    let tree = drawn_tree(project, drawn);
    let set = project.texture_set(inputs.ts).map_err(|error| error.to_string())?;
    let channels = drawn_channels(drawn, &set.channel_list());

    // Compile the stack below the folder and the folder drawn over that stack
    let walk = project.walk(inputs.ts);
    let at = walk.iter().position(|&(id, _)| id == folder).ok_or("The folder's place is missing.")?;
    let below: Vec<LayerId> = walk.iter().take(at).map(|&(id, _)| id).collect();
    let mut with_folder = below.clone();
    with_folder.push(folder);
    let under = FlattenProbe::new(project, inputs.ts, folder, &below, (drawn.id, &[]), false)?.compile(inputs)?;
    let shown_project = FlattenProbe::new(project, inputs.ts, folder, &with_folder, (drawn.id, &channels), false)?;
    let shown = shown_project.compile(inputs)?;

    // Preserve lower anchors and stack reads when restarting the folder over black and white
    let draw = shown_project.drawn.filter(|&id| shown.has_draw(id)).ok_or("The folder's draw is missing from its program.")?;
    let from = shown.draw_start(draw).filter(|_| tree.iter().any(|layer| layer.reads_stack()));
    let alone = match from {
        Some(_) => None,
        None => Some(FlattenProbe::new(project, inputs.ts, folder, &[folder], (drawn.id, &channels), false)?.compile(inputs)?),
    };

    // Match the CPU mask for an enabled mask or a geometry restriction on the folder row
    let masked = mask_owner.mask.as_ref().is_some_and(|mask| mask.enabled) || own.geometry_mask.is_some();
    let mut mask = match masked && !channels.is_empty() {
        true => Some(folder_mask(inputs, folder, (drawn.id, &channels), &with_folder)?),
        false => None,
    };
    let mut probes: Vec<CompositeProgram> = [Some(under), Some(shown), alone].into_iter().flatten().collect();
    let over_black_and_white = probes.len() - 1;
    let mut content = Vec::new();
    let mut masks = Vec::new();
    for (rows, tiles) in bands(inputs) {
        let mask = match &mut mask {
            Some(program) => Some(renderer.capture_on_gpu(gpu.0, gpu.1, (inputs.ts, set.size()), rows.clone(), program)?),
            None => None,
        };
        for &channel in &channels {
            let slot = channel_slot(channel);
            let mut values = Vec::with_capacity(4);
            for (program, start) in [(0, None), (1, None), (over_black_and_white, Some(0.0)), (over_black_and_white, Some(1.0))] {
                let program = &mut probes[program];
                program.set_capture(FlattenCapture { slot, from: start.and(from), start, ..FlattenCapture::default() });
                values.push(renderer.capture_on_gpu(gpu.0, gpu.1, (inputs.ts, set.size()), rows.clone(), program)?);
            }
            let [under, shown, low, high] = <[Vec<f32>; 4]>::try_from(values).map_err(|_| "A folder probe is missing.")?;
            for &tile in &tiles {
                match folder_tile(inputs, channel, ([&low, &high, &shown, &under], rows.start), mask.as_deref(), tile) {
                    Ok(Some(flat)) => content.push(flat),
                    Ok(None) => {}
                    Err(error) => return Ok(Err(error)),
                }
            }
        }

        if let Some(values) = &mask {
            masks.extend(tiles.iter().map(|&tile| mask_tile(inputs, (values, rows.start), tile)));
        }
    }

    Ok(Ok((content, masks)))
}

/// The probe of `folder`'s mask (drawing `content`'s `channels`) over the stack `shown` below it:
/// the mask with its geometry and height parts where the folder's group opens. A folder with only
/// a geometry part (no enabled mask) gets a white mask, so its group opens and its parts limit it.
fn folder_mask(inputs: &FlattenInputs<'_>, folder: LayerId, content: (LayerId, &[Channel]), shown: &[LayerId]) -> Result<CompositeProgram, String> {
    let alone = FlattenProbe::new(inputs.project, inputs.ts, folder, shown, content, true)?;
    let mut program = alone.compile(inputs)?;
    let at = alone.drawn.and_then(|drawn| program.group_start(drawn)).ok_or("The folder's mask is missing from its program.")?;
    program.set_capture(FlattenCapture { mask: Some(at), ..FlattenCapture::default() });
    Ok(program)
}

/// Rows of the set and the tiles to flatten in them
type Band = (std::ops::Range<u32>, Vec<(u32, u32)>);

/// The set's rows in bands of [`BAND_ROWS`], each with the tiles to flatten in it
fn bands(inputs: &FlattenInputs<'_>) -> Vec<Band> {
    let height = inputs.gbuf.height;
    (0..height.div_ceil(BAND_ROWS))
        .map(|band| {
            let rows = band * BAND_ROWS..((band + 1) * BAND_ROWS).min(height);
            let tiles = inputs.tiles.iter().copied().filter(|&(_, ty)| rows.contains(&(ty * TILE))).collect();
            (rows, tiles)
        })
        .filter(|(_, tiles): &(_, Vec<_>)| !tiles.is_empty())
        .collect()
}

/// The visible layers folder `folder` draws, through folders and instances (an instance draws its source whatever the source's own visibility)
fn drawn_tree<'a>(project: &'a Project, folder: &Layer) -> Vec<&'a Layer> {
    let mut drawn = Vec::new();
    let mut todo: Vec<(LayerId, usize)> = folder.children().iter().map(|&id| (id, 0)).collect();
    while let Some((id, depth)) = todo.pop() {
        let Some(layer) = project.layers.get(&id).filter(|layer| layer.visible && depth <= 2 * texturecraft_core::project::MAX_DEPTH) else { continue };

        drawn.push(layer);
        if let Some(content) = project.content_layer(id) {
            if content.id != id {
                drawn.push(content);
            }

            todo.extend(content.children().iter().map(|&child| (child, depth + 1)));
        }
    }

    drawn
}

/// Whether a base colour effect of `layer` reads its other channels as a material (lighting, PBR Validate)
fn lights_material_of(layer: &Layer) -> bool {
    layer.content_effects.iter().any(|effect| effect.visible && lights_material(&effect.kind))
}

/// The channels of texture set channels `set` that `drawn` lays down (enabled, not off or at zero opacity)
fn drawn_channels(drawn: &Layer, set: &[Channel]) -> Vec<Channel> {
    set.iter().copied().filter(|&channel| drawn.blend(channel).is_some_and(|blend| blend.mode != BlendMode::Disable && blend.opacity > 0.0)).collect()
}

/// The covered texels of tile `(tx, ty)`: (index in a band of rows from `top`, offset in the tile)
fn covered<'a>(inputs: &'a FlattenInputs<'_>, (tx, ty): (u32, u32), top: u32) -> impl Iterator<Item = (usize, usize)> + 'a {
    let gbuf = inputs.gbuf.as_ref();
    let (width, height) = (gbuf.width, gbuf.height);
    (0..TILE).flat_map(|y| (0..TILE).map(move |x| (x, y))).filter_map(move |(x, y)| {
        let (px, py) = (tx * TILE + x, ty * TILE + y);
        let covered = px < width && py < height && py >= top && gbuf.tri.get((py * width + px) as usize).is_some_and(|tri| *tri != NO_TRI);
        covered.then(|| (((py - top) * width + px) as usize, (y * TILE + x) as usize))
    })
}

/// A tile's buffer of `channel` with nothing laid down (signed channels at encoded zero)
fn empty_tile(channel: Channel) -> Vec<u16> {
    let comps = channel.components();
    let mut buffer = vec![0; TILE_AREA * (comps + 1)];
    if channel.kind() == ChannelKind::Signed {
        for pixel in buffer.chunks_exact_mut(comps + 1) {
            pixel.iter_mut().take(comps).for_each(|value| *value = to_u16_signed(0.0));
        }
    }
    buffer
}

/// Encode premultiplied `values` (and coverage last) of `channel` into texel `pixel`
fn encode(channel: Channel, pixel: &mut [u16], values: [f32; 4]) {
    let comps = channel.components();
    let signed = channel.kind() == ChannelKind::Signed;
    for (slot, value) in pixel.iter_mut().zip(values).take(comps) {
        *slot = if signed { to_u16_signed(value) } else { to_u16(value) };
    }
    if let Some(slot) = pixel.get_mut(comps) {
        *slot = to_u16(values[3]);
    }
}

/// Four f32 at texel `at` of a capture
fn texel(values: &[f32], at: usize) -> [f32; 4] {
    values.get(at * 4..at * 4 + 4).and_then(|texel| <[f32; 4]>::try_from(texel).ok()).unwrap_or_default()
}

/// One tile of a layer-alone capture of `channel`; None where it lays nothing down
fn layer_tile(inputs: &FlattenInputs<'_>, channel: Channel, (values, top): (&[f32], u32), tile: (u32, u32)) -> Option<FlatTile> {
    let comps = channel.components();
    let mut buffer = empty_tile(channel);
    let mut laid_down = false;
    for (at, offset) in covered(inputs, tile, top) {
        let [r, g, b, coverage] = texel(values, at);
        let coverage = coverage.clamp(0.0, 1.0);
        if coverage <= 0.0 {
            continue;
        }

        laid_down = true;
        if let Some(pixel) = buffer.get_mut(offset * (comps + 1)..(offset + 1) * (comps + 1)) {
            encode(channel, pixel, [r, g, b, coverage]);
        }
    }
    laid_down.then_some((channel, tile, buffer))
}

/// One tile of a folder's `channel` from its probes `[low, high, shown, under]`; None where it
/// lays nothing down, an error where its result leaves the channel's range and its `mask` (none: shown everywhere) shows it
fn folder_tile(
    inputs: &FlattenInputs<'_>,
    channel: Channel,
    ([low, high, shown, under], top): ([&[f32]; 4], u32),
    mask: Option<&[f32]>,
    tile: (u32, u32),
) -> Result<Option<FlatTile>, FlattenFolderError> {
    let comps = channel.components();
    let mut buffer = empty_tile(channel);
    let mut laid_down = false;
    for (at, offset) in covered(inputs, tile, top) {
        let rgb = |values: &[f32]| {
            let [r, g, b, _] = texel(values, at);
            [r, g, b]
        };
        let (premultiplied, clipped) = folder_texel([&rgb(low), &rgb(high), &rgb(shown), &rgb(under)], comps, channel.kind() == ChannelKind::Signed);
        if clipped && mask.map_or(1.0, |mask| texel(mask, at)[0]) > 0.0 {
            return Err(FlattenFolderError::ValueOutOfRange);
        }

        let Some(premultiplied) = premultiplied else { continue };

        laid_down = true;
        if let Some(pixel) = buffer.get_mut(offset * (comps + 1)..(offset + 1) * (comps + 1)) {
            encode(channel, pixel, premultiplied);
        }
    }
    Ok(laid_down.then_some((channel, tile, buffer)))
}

/// One tile of a folder's mask capture: the mask value and full coverage on covered texels
fn mask_tile(inputs: &FlattenInputs<'_>, (values, top): (&[f32], u32), tile: (u32, u32)) -> FlatMaskTile {
    let mut buffer = vec![0; TILE_AREA * 2];
    for (at, offset) in covered(inputs, tile, top) {
        if let Some(pixel) = buffer.get_mut(offset * 2..offset * 2 + 2) {
            pixel.copy_from_slice(&[to_u16(texel(values, at)[0]), u16::MAX]);
        }
    }
    (tile, buffer)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
