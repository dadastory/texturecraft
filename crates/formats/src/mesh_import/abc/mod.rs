//! Alembic (`.abc`) scene import through the shared bounded reader.

#[cfg(test)]
mod tests;

use texturecraft_geom::glam::{Mat3, Mat4, Vec2, Vec3};

use super::{Corner, PolygonSink, RawMesh};
use crate::{FormatError, Result, malformed};

const KIND: &str = "Alembic";
const DEFAULT_MATERIAL: &str = "Default";
/// Real-world Alembic files (e.g. Blender's `long-names.abc`) exceed 64 nested transforms; 256
/// accommodates them while keeping `craft-mesh`'s recursive walk stack-safe and bounded.
const MAX_DEPTH: usize = 256;

fn limits() -> craft_mesh::Limits {
    const MAX_NODES: usize = 1_000_000;

    craft_mesh::Limits { max_nodes: MAX_NODES, max_depth: MAX_DEPTH, ..super::mesh_reader_limits() }
}

fn convert(e: craft_mesh::Error) -> FormatError {
    match e {
        craft_mesh::Error::TooLarge(s) => FormatError::TooLarge(s),
        craft_mesh::Error::Unsupported(s) => FormatError::Unsupported(s),
        e => FormatError::Invalid(e.to_string()),
    }
}

pub(crate) fn read(bytes: &[u8]) -> Result<RawMesh> {
    crate::guard(KIND, || read_inner(bytes))
}

fn read_inner(bytes: &[u8]) -> Result<RawMesh> {
    let lim = limits();
    let scene = craft_mesh::abc::read(bytes, &lim).map_err(convert)?;
    let to_mat = |m: craft_mesh::Mat4| Mat4::from_cols_array(&m.map(|v| v as f32));

    let mut sink = PolygonSink::default();
    for w in scene.warnings {
        sink.warn(w);
    }

    let mut placements = vec![None; scene.meshes.len()];
    let mut stack: Vec<(usize, Mat4, usize)> = scene.roots.iter().rev().map(|&r| (r, Mat4::IDENTITY, 0)).collect();
    let mut visits = 0usize;
    while let Some((id, parent, depth)) = stack.pop() {
        visits += 1;
        if visits > lim.max_nodes || depth > lim.max_depth {
            return Err(FormatError::TooLarge("Alembic objects are nested too deeply or shared too often".into()));
        }

        let node = scene.nodes.get(id).ok_or_else(|| malformed(KIND, "node index out of range"))?;
        let world = parent * to_mat(node.transform);

        if let Some(mesh_idx) = node.mesh {
            let placement = placements.get_mut(mesh_idx).ok_or_else(|| malformed(KIND, "mesh index out of range"))?;
            *placement = Some(world);
        }
        stack.extend(node.children.iter().rev().map(|&c| (c, world, depth + 1)));
    }

    // The reader records meshes in archive order. A transform that disables inheritance
    // becomes a separate root, so hierarchy traversal can visit its mesh later.
    for (mesh, placement) in scene.meshes.iter().zip(placements) {
        let world = placement.ok_or_else(|| malformed(KIND, "mesh has no placement"))?;
        let normal_transform = Mat3::from_mat4(world).inverse().transpose();
        let flip = world.determinant() < 0.0;
        sink.part = mesh.name.clone();
        let uvs = mesh.uv_sets.first();
        for part in &mesh.parts {
            let material = part.material.and_then(|m| scene.materials.get(m)).map_or(DEFAULT_MATERIAL, |m| m.name.as_str());
            for face in part.faces() {
                let mut corners = Vec::with_capacity(face.len());
                for c in face {
                    let p = mesh.positions.get(c.position as usize).ok_or_else(|| malformed(KIND, "position index out of range"))?;
                    let p = world.transform_point3(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
                    let n = if c.normal == craft_mesh::NONE {
                        None
                    } else {
                        let n = mesh.normals.get(c.normal as usize).ok_or_else(|| malformed(KIND, "normal index out of range"))?;
                        Some(normal_transform * Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32))
                    };
                    let uv = if c.uv == craft_mesh::NONE { None } else { uvs.and_then(|s| s.get(c.uv as usize)).map(|v| Vec2::new(v[0], v[1])) };
                    corners.push(Corner { p, n, uv, color: None });
                }
                if flip {
                    corners.reverse();
                }
                sink.polygon(material, &corners)?;
            }
        }
    }

    Ok(sink.finish())
}
