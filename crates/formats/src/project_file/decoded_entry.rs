use std::io::Read;
use std::sync::Arc;

use texturecraft_core::project::REBUILT_MESH_UVS_VERSION;
use texturecraft_core::{BakePaintTarget, BakedMap, Channel, LayerId, Project};
use texturecraft_geom::glam::Vec2;
use texturecraft_texel::TileImage;

use super::uv_layout::{MAX_UV_LAYOUT_BYTES, UV_LAYOUT_ENTRY, read_uv_layout};
use super::{
    BakePaintData, Charged, KIND, LoadBudget, MAX_THUMBNAIL, ProjectFile, STROKE_REPLAY_ENTRY, StrokeReplayData, read_all, read_baked, read_tiles, recovery,
    sanitize_resource_name, texture_set_of, zip_err,
};
use crate::{FormatError, Result, malformed};

/// What one archive entry holds. Entries decode on any thread and apply in archive order.
pub(super) enum DecodedEntry {
    Skip,
    UnknownBakedMap,
    Thumbnail(Vec<u8>),
    StrokeReplay(Result<Vec<u8>>),
    Resource(String, Vec<u8>),
    BakeMesh { cage: bool, name: String, bytes: Vec<u8> },
    BakePaint((usize, BakePaintTarget), BakePaintData),
    Mesh(String, Vec<u8>),
    UvLayout(Vec<Vec2>),
    Layer((LayerId, Channel), TileImage),
    Mask(LayerId, TileImage),
    Baked { name: String, texture_set: usize, map: BakedMap, width: u32, height: u32, data: Vec<f32> },
}

/// Decode one ZIP entry. Checks across entries happen in [`DecodedEntry::apply`].
pub(super) fn decode_entry(
    entry: zip::result::ZipResult<zip::read::ZipFile<'_, impl Read>>,
    project: &Project,
    version: u32,
    budget: &LoadBudget,
) -> Charged<DecodedEntry> {
    let mut entry = match entry {
        Ok(entry) => entry,
        Err(error) => return (0, Err(zip_err(error))),
    };

    let declared_bytes = entry.size();
    let name = match entry.name() {
        Ok(name) => name.into_owned(),
        Err(error) => return (0, Err(zip_err(error))),
    };

    let bad = |message: String| (0, Err(malformed(KIND, message)));
    let layer_size = |id: LayerId| texture_set_of(project, id).and_then(|index| project.texture_sets.get(index)).map(|set| set.size());

    if name == "thumbnail.png" {
        let (bytes, result) = read_all(&mut entry, MAX_THUMBNAIL, budget, &name);
        (bytes, result.map(DecodedEntry::Thumbnail))
    } else if name == STROKE_REPLAY_ENTRY {
        let (bytes, result) = read_all(&mut entry, u64::MAX, budget, &name);
        (bytes, Ok(DecodedEntry::StrokeReplay(result)))
    } else if let Some(resource_name) = name.strip_prefix("resources/") {
        if resource_name.is_empty() || sanitize_resource_name(resource_name) != resource_name {
            return bad(format!("bad resource name {name}"));
        }

        let (bytes, result) = read_all(&mut entry, u64::MAX, budget, &name);
        (bytes, result.map(|data| DecodedEntry::Resource(resource_name.to_string(), data)))
    } else if let Some((directory, file)) = name.split_once('/').filter(|(directory, _)| matches!(*directory, "highpoly" | "cage")) {
        if file.is_empty() || sanitize_resource_name(file) != file {
            return bad(format!("bad mesh name {name}"));
        }

        let (bytes, result) = read_all(&mut entry, u64::MAX, budget, &name);
        (bytes, result.map(|data| DecodedEntry::BakeMesh { cage: directory == "cage", name: file.to_string(), bytes: data }))
    } else if let Some(rest) = name.strip_prefix("bake_paint/").and_then(|name| name.strip_suffix(".bin")) {
        let Some((texture_set, target)) = rest.split_once('_') else { return bad(format!("bad entry {name}")) };
        let Ok(texture_set) = texture_set.parse::<usize>() else { return bad(format!("bad entry {name}")) };

        if texture_set >= project.texture_sets.len() {
            return bad(format!("unknown texture set in {name}"));
        }

        let target = match target {
            "cage" => BakePaintTarget::Cage,
            "skew" => BakePaintTarget::Skew,
            _ => return bad(format!("unknown bake paint target in {name}")),
        };

        let (bytes, result) = read_baked(&mut entry, declared_bytes, 1, budget, &name);
        (bytes, result.map(|(width, height, values)| DecodedEntry::BakePaint((texture_set, target), BakePaintData { width, height, values })))
    } else if let Some(ext) = name.strip_prefix("mesh.").filter(|e| !e.contains('/')) {
        let (bytes, result) = read_all(&mut entry, u64::MAX, budget, &name);
        (bytes, result.map(|data| DecodedEntry::Mesh(ext.to_string(), data)))
    } else if name == UV_LAYOUT_ENTRY {
        if version < REBUILT_MESH_UVS_VERSION || !project.mesh_rebuild_uvs {
            return bad(format!("{UV_LAYOUT_ENTRY} requires format {REBUILT_MESH_UVS_VERSION} or later and rebuilt mesh UVs"));
        }

        if declared_bytes > MAX_UV_LAYOUT_BYTES {
            return (0, Err(FormatError::TooLarge(format!("{UV_LAYOUT_ENTRY} is larger than {MAX_UV_LAYOUT_BYTES} bytes"))));
        }

        // Charged as declared before reading, as the layout reader trusts the size
        if declared_bytes > budget.remaining() {
            return (declared_bytes, Ok(DecodedEntry::Skip));
        }

        (declared_bytes, read_uv_layout(&mut entry, declared_bytes).map(DecodedEntry::UvLayout))
    } else if let Some(rest) = name.strip_prefix("pixels/layer_").and_then(|r| r.strip_suffix(".bin")) {
        let Some((id, channel_id)) = rest.split_once('_') else { return bad(format!("bad entry name {name}")) };
        let Ok(id) = id.parse().map(LayerId) else { return bad(format!("bad entry name {name}")) };
        let Some(channel) = Channel::ALL.into_iter().find(|channel| channel.id() == channel_id) else { return bad(format!("unknown channel in {name}")) };

        // Drop pixels of layers that are no longer in any stack
        let Some(size) = layer_size(id) else { return (0, Ok(DecodedEntry::Skip)) };

        let (bytes, result) = read_tiles(&mut entry, size, channel.components() + 1, budget, &name);
        (bytes, result.map(|img| DecodedEntry::Layer((id, channel), img)))
    } else if let Some(rest) = name.strip_prefix("pixels/mask_").and_then(|r| r.strip_suffix(".bin")) {
        let Ok(id) = rest.parse().map(LayerId) else { return bad(format!("bad entry name {name}")) };
        let Some(size) = layer_size(id) else { return (0, Ok(DecodedEntry::Skip)) };

        let (bytes, result) = read_tiles(&mut entry, size, 2, budget, &name);
        (bytes, result.map(|img| DecodedEntry::Mask(id, img)))
    } else if let Some(rest) = name.strip_prefix("baked/").and_then(|r| r.strip_suffix(".bin")) {
        let Some((texture_set, map)) = rest.split_once('_') else { return bad(format!("bad entry name {name}")) };
        let Ok(texture_set) = texture_set.parse::<usize>() else { return bad(format!("bad entry name {name}")) };
        let Some(map) = recovery::baked_map(map) else { return (0, Ok(DecodedEntry::UnknownBakedMap)) };

        if texture_set >= project.texture_sets.len() {
            return (0, Ok(DecodedEntry::Skip));
        }

        let (bytes, result) = read_baked(&mut entry, declared_bytes, map.components(), budget, &name);
        (bytes, result.map(|(width, height, data)| DecodedEntry::Baked { name, texture_set, map, width, height, data }))
    } else {
        // Ignore entries from newer minor revisions
        (0, Ok(DecodedEntry::Skip))
    }
}

impl DecodedEntry {
    /// Apply one decoded entry in archive order.
    pub(super) fn apply(self, project_file: &mut ProjectFile, recovered: &mut bool) -> Result<()> {
        match self {
            Self::Skip => {}
            Self::UnknownBakedMap => *recovered = true,
            Self::Thumbnail(png) => project_file.thumbnail = Some(png),
            Self::StrokeReplay(Ok(bytes)) => project_file.stroke_replay = Some(StrokeReplayData::loaded(bytes)),
            Self::StrokeReplay(Err(FormatError::Malformed { .. })) => {
                project_file.warnings.push("Could not read recorded paint strokes. The project's raster paint is available.".into());
            }
            Self::StrokeReplay(Err(error)) => return Err(error),
            Self::Resource(name, bytes) => {
                project_file.resources.insert(name, bytes);
            }
            Self::BakeMesh { cage: true, name, bytes } => project_file.cage = Some((name, bytes)),
            Self::BakeMesh { cage: false, name, bytes } => project_file.high_poly.push((name, bytes)),
            Self::BakePaint(key, data) => {
                project_file.bake_paint.insert(key, data);
            }
            Self::Mesh(ext, bytes) => project_file.mesh = Some((ext, bytes)),
            Self::UvLayout(layout) => project_file.mesh_uvs = Some(layout),
            Self::Layer(key, img) => {
                project_file.pixels.layers.insert(key, img);
            }
            Self::Mask(id, img) => {
                project_file.pixels.masks.insert(id, img);
            }
            Self::Baked { name, texture_set, map, width, height, data } => {
                let maps = project_file.baked.entry(texture_set).or_default();
                if maps.maps.is_empty() {
                    maps.resolution = width;
                } else if maps.resolution != width || maps.maps.keys().next().is_some_and(|k| maps.height(*k) != height) {
                    return Err(malformed(KIND, format!("{name}: baked maps of one texture set differ in size")));
                }

                maps.maps.insert(map, Arc::new(data));
            }
        }

        Ok(())
    }
}
