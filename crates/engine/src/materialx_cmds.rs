//! `file.importMaterialX`: a MaterialX (`.mtlx`) material becomes one fill layer.
//!
//! The document is read by [`texturecraft_formats::materialx_read`]; here its image files are
//! loaded (only from the document's own folder and below: a document is untrusted, and its
//! `file` values must not reach other files), added to the project as resources and set as the
//! fill's sources, with constants as uniform sources. A `<UDIM>` image on a UV-tiled texture set
//! loads one file per UV tile of the set; each tile then reads its own image. The whole import is
//! one undo step. Channels the texture set doesn't have, images that can't be read and anything
//! the reader skipped are reported in `warnings`; the import goes ahead with the rest.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use texturecraft_core::{Channel, Fill, Layer, LayerKind, NormalFormat, Projection, Source, UDIM_RANGE};
use texturecraft_formats::materialx_read::{Material, Value as Mtlx};

use crate::commands::{CommandSpec, always};
#[cfg(not(target_arch = "wasm32"))]
use crate::commands::{bad, strp};
use crate::{EngineError, Result, Session, cmd};

/// The tile number a MaterialX image file names with `<UDIM>`
const UDIM_TOKEN: &str = "<UDIM>";

/// The tile of a set without UV tiles
const FIRST_UDIM_TILE: u32 = *UDIM_RANGE.start();

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "file.importMaterialX",
        "Import MaterialX material...",
        ["File"],
        None,
        "{path: a .mtlx file, material?: the surfacematerial to read (default: the first), name?: layer name} → {layer, material, channels, resources, warnings}: one fill layer with the material's textures (read from the file's folder) and values; open_pbr_surface, standard_surface and gltf_pbr are read",
        always,
        import
    )]
}

/// Loads an image file named in the document (relative to it): its bytes, or why not.
pub type Loader<'a> = &'a dyn Fn(&str) -> std::result::Result<Vec<u8>, String>;

type LocatedImage = (Vec<u8>, Option<texturecraft_core::ResourceSource>);

/// Loads an image file named in the document with at most the given bytes
type LocatedLoader<'a> = &'a dyn Fn(&str, u64) -> std::result::Result<LocatedImage, SkippedImage>;

mod skipped_image;
use skipped_image::SkippedImage;

/// The share of memory Max RAM for file work gives an import (unbounded in the browser)
fn file_work_budget() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    return texturecraft_formats::configured_ram_budget();
    #[cfg(target_arch = "wasm32")]
    return u64::MAX;
}

impl Session {
    /// Add `material` as a fill layer on the active texture set, loading its images with `load`.
    /// Returns the reply of `file.importMaterialX`.
    pub fn import_material(&mut self, material: Material, name: Option<&str>, load: Loader) -> Result<Value> {
        self.import_material_within(material, name, load, file_work_budget())
    }

    /// [`Session::import_material`] whose image files and decoded images together hold at most
    /// `budget_bytes`; more fails the import and changes nothing
    pub fn import_material_within(&mut self, material: Material, name: Option<&str>, load: Loader, budget_bytes: u64) -> Result<Value> {
        let load = |file: &str, max_bytes: u64| {
            let bytes = load(file).map_err(SkippedImage::Unreadable)?;
            if bytes.len() as u64 > max_bytes {
                return Err(SkippedImage::OverBudget);
            }

            Ok((bytes, None))
        };
        self.import_material_with_sources(material, name, &load, budget_bytes)
    }

    fn import_material_with_sources(&mut self, material: Material, name: Option<&str>, load: LocatedLoader, budget_bytes: u64) -> Result<Value> {
        let mut warnings = material.warnings.clone();
        let ts = self.ts();
        let available = self.doc.project.texture_set(ts).map(|t| t.channel_list()).unwrap_or_default();
        let mut fill = Fill { projection: Projection::Uv { scale: material.uv_tiling, rotation: 0.0, offset: [0.0, 0.0] }, ..Fill::default() };

        // A UV-tiled set reads each tile from its own file of a `<UDIM>` image
        let uv_tiles = self.doc.project.texture_set(ts).map(|set| set.uv_tiles.clone()).unwrap_or_default();
        let mut added: Vec<(String, Arc<Vec<u8>>)> = Vec::new();
        let mut decoded = Vec::new();
        let mut sources = Vec::new();
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        let mut channels: Vec<Channel> = Vec::new();

        // Every file's bytes and decoded texels stay until the import ends: they share Max RAM for file work
        let mut remaining_bytes = budget_bytes;
        let mut over_budget = false;

        // The resource holding image file `file`: loaded once, however many channels name it
        let mut resource_of = |file: &str| -> std::result::Result<String, SkippedImage> {
            if let Some(name) = names.get(file) {
                return Ok(name.clone());
            }

            let (bytes, source) = load(file, remaining_bytes)?;
            let file_bytes = bytes.len() as u64;
            let (retained, peak) = texturecraft_formats::image_pixel_bytes(&bytes, 0).map_err(|error| SkippedImage::Unreadable(error.to_string()))?;
            let left = remaining_bytes.checked_sub(file_bytes).filter(|left| *left >= peak).ok_or(SkippedImage::OverBudget)?;

            // A file skipped as unreadable holds nothing: only what the import keeps counts
            let image = texturecraft_formats::decode_image(&bytes).map_err(|e| SkippedImage::Unreadable(e.to_string()))?;
            remaining_bytes = left - retained;
            let leaf = file.rsplit(['/', '\\']).next().unwrap_or(file);
            let base = texturecraft_formats::sanitize_resource_name(leaf);
            let unique = crate::resource_cmds::unique_resource_name(base, |name| {
                self.doc.resources.contains_key(name) || added.iter().any(|(added_name, _)| added_name == name)
            });

            sources.extend(source.map(|source| (unique.clone(), source)));
            added.push((unique.clone(), Arc::new(bytes)));
            decoded.push((unique.clone(), crate::resource_cmds::decoded(image)));
            names.insert(file.to_string(), unique.clone());
            Ok(unique)
        };
        for (channel, value) in &material.channels {
            if !available.contains(channel) {
                warnings.push(format!("{} was skipped: this texture set has no such channel", channel.id()));
                continue;
            }

            let source = match value {
                Mtlx::Constant(c) => Source::Uniform(*c),
                Mtlx::Image(file) if file.contains(UDIM_TOKEN) && !uv_tiles.is_empty() => {
                    let mut tiles = BTreeMap::new();
                    for tile in &uv_tiles {
                        let tile_file = file.replace(UDIM_TOKEN, &tile.to_string());
                        match resource_of(&tile_file) {
                            Ok(resource) => {
                                tiles.insert(*tile, resource);
                            }
                            Err(SkippedImage::Unreadable(e)) => warnings.push(format!("{} tile {tile} was skipped: {tile_file}: {e}", channel.id())),
                            Err(SkippedImage::OverBudget) => over_budget = true,
                        }
                    }
                    if tiles.is_empty() {
                        continue;
                    }

                    Source::ImageTiles { tiles, normal_format: NormalFormat::OpenGl }
                }
                Mtlx::Image(file) => {
                    // A set without UV tiles is the one tile 1001
                    let file = file.replace(UDIM_TOKEN, &FIRST_UDIM_TILE.to_string());
                    match resource_of(&file) {
                        Ok(resource) => Source::image(resource),
                        Err(SkippedImage::Unreadable(e)) => {
                            warnings.push(format!("{} was skipped: {file}: {e}", channel.id()));
                            continue;
                        }

                        Err(SkippedImage::OverBudget) => {
                            over_budget = true;
                            continue;
                        }
                    }
                }
            };
            fill.sources.insert(*channel, source);
            channels.push(*channel);
        }
        if over_budget {
            return Err(EngineError::Other(format!(
                "file.importMaterialX: the image files of {:?} and their decoded pixels need more memory than Max RAM for file work allows",
                material.name
            )));
        }

        if channels.is_empty() {
            let why = if warnings.is_empty() { String::new() } else { format!(" ({})", warnings.join("; ")) };
            return Err(EngineError::Other(format!("file.importMaterialX: nothing to import from {:?}{why}", material.name)));
        }

        let layer_name = name.map(str::to_string).unwrap_or_else(|| self.doc.project.next_layer_name(ts, &material.name));
        let resource_names: Vec<String> = added.iter().map(|(n, _)| n.clone()).collect();
        let id = self.edit("Import MaterialX material", |s| {
            for (n, bytes) in &added {
                s.doc.resources.insert(n.clone(), bytes.clone());
            }
            s.doc.project.resource_sources.extend(sources);
            let id = s.doc.project.alloc_id();
            crate::layer_cmds::insert_selected(s, Layer::new(id, layer_name, LayerKind::Fill(fill), &channels))
        })?;
        self.images.extend(decoded);

        Ok(json!({
            "layer": id.0,
            "material": material.name,
            "channels": channels.iter().map(|c| c.id()).collect::<Vec<_>>(),
            "resources": resource_names,
            "warnings": warnings,
        }))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn import(s: &mut Session, p: &Value) -> Result<Value> {
    use std::path::{Component, Path};
    let cmd = "file.importMaterialX";
    let path = strp(p, "path").filter(|s| !s.trim().is_empty()).ok_or_else(|| bad(cmd, "`path` is required"))?;
    let meta = std::fs::metadata(path).map_err(|e| bad(cmd, format!("cannot read {path}: {e}")))?;
    if !meta.is_file() || meta.len() > texturecraft_formats::materialx_read::MAX_BYTES as u64 {
        return Err(bad(cmd, format!("{path} is not a MaterialX file of a readable size")));
    }

    let bytes = std::fs::read(path).map_err(|e| bad(cmd, format!("cannot read {path}: {e}")))?;
    let material = texturecraft_formats::materialx_read::read_materialx(&bytes, strp(p, "material")).map_err(|e| bad(cmd, format!("{path}: {e}")))?;
    let folder = Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dir = folder.canonicalize().map_err(|e| bad(cmd, format!("cannot read the folder of {path}: {e}")))?;
    let load = |file: &str, max_bytes: u64| -> std::result::Result<LocatedImage, SkippedImage> {
        let rel = Path::new(&file);
        let outside = || SkippedImage::Unreadable("the file is outside the material's folder".into());
        if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir)) {
            return Err(outside());
        }

        let full = dir.join(rel).canonicalize().map_err(|e| SkippedImage::Unreadable(e.to_string()))?;
        if !full.starts_with(&dir) {
            return Err(outside());
        }

        let meta = std::fs::metadata(&full).map_err(|e| SkippedImage::Unreadable(e.to_string()))?;

        // Avoid blocking on pipes and devices
        if !meta.is_file() {
            return Err(SkippedImage::Unreadable("it is not a regular file".into()));
        }

        if meta.len() > max_bytes {
            return Err(SkippedImage::OverBudget);
        }

        let source = full.to_str().map(crate::resource_update_cmds::file_source);
        let bytes = crate::resource_cmds::read_resource_file(cmd, &full, max_bytes).map_err(|e| SkippedImage::Unreadable(e.to_string()))?;
        Ok((bytes, source))
    };
    s.import_material_with_sources(material, strp(p, "name"), &load, file_work_budget())
}

#[cfg(target_arch = "wasm32")]
fn import(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Other("file paths are not available in the browser".into()))
}
