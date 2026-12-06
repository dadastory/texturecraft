//! # texturecraft-geom
//!
//! Geometry for TextureCraft: the [`Mesh`] type with normals and MikkTSpace tangents, built-in
//! [`primitives`] (material ball, sphere, cube, …), a [`Bvh`] for ray casts and box queries,
//! the UV-space [`UvGBuffer`] that maps texels to surface points, and the [`OrbitCamera`].
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod bvh;
pub mod camera;
pub mod gbuffer;
pub mod mesh;
pub mod primitives;
pub mod triangle_partition;
pub mod unwrap;
mod uv_seam;
mod uv_seam_side;

pub use bvh::{Bvh, Hit};
pub use camera::{OrbitCamera, Ray};
pub use gbuffer::{NO_TRI, Surface, UvGBuffer, surface_at};
pub use glam;
pub use mesh::{BaseColor, Mesh, SubMesh};
pub use triangle_partition::TrianglePartition;
pub use uv_seam::UvSeam;
pub use uv_seam_side::UvSeamSide;

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum GeomError {
    #[error("invalid mesh: {0}")]
    Invalid(String),
    #[error("Not enough memory for a {width} x {height} UV map")]
    OutOfMemory { width: u32, height: u32 },
}

pub type Result<T> = std::result::Result<T, GeomError>;
