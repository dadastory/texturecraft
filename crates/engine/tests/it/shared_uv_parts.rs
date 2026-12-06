//! Mesh parts that share UV coordinates (mirrored/symmetric models): a 3D brush stroke or
//! path on any of them paints the shared texels, not only the part that owns them in the
//! G-buffer. Driven through engine commands the way agents paint.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use texturecraft_engine::brush_device::BrushBackend;
use texturecraft_engine::core::Channel;
use texturecraft_engine::geom::glam::{Vec2, Vec3, Vec4};
use texturecraft_engine::geom::{Mesh, primitives};
use texturecraft_engine::{Session, execute};

mod brush_start_counter;

use brush_start_counter::BrushStartCounter;

const TEXTURE_SIZE: f32 = 256.0;
const VIEWPORT: f32 = 400.0;

fn session(mesh: Mesh) -> Session {
    let mut session = Session::new_project("t", mesh, "builtin:test", None, TEXTURE_SIZE as u32).unwrap();
    session.viewport = Vec2::splat(VIEWPORT);
    session.camera.yaw = 0.0;
    session.camera.pitch = 0.0;
    session.update();
    execute(&mut session, "tool.material", &json!({"channel": "baseColor", "color": [1.0, 0.0, 0.0]})).unwrap();
    execute(&mut session, "tool.brush", &json!({"size": 6, "hardness": 90})).unwrap();
    session
}

/// Two 2×2 walls side by side along X, both facing the camera (+Z), with identical UVs:
/// two mesh parts sharing one UV island. Wall UVs run (x + 1) / 2, so the first wall's point
/// (-0.5, 0) is uv (0.25, 0.5) and the second wall's point (4.5, 0) — its unshifted twin
/// (0.5, 0) — is uv (0.75, 0.5).
fn two_walls_sharing_uvs() -> Mesh {
    let mut wall = primitives::plane(2.0, 8);
    for point in &mut wall.positions {
        *point = Vec3::new(point.x, -point.z, 0.0);
    }
    wall.normals.iter_mut().for_each(|normal| *normal = Vec3::Z);
    wall.tangents.iter_mut().for_each(|tangent| *tangent = Vec4::new(1.0, 0.0, 0.0, 1.0));

    let vertices_per_wall = wall.positions.len() as u32;
    let positions: Vec<Vec3> = wall.positions.iter().copied().chain(wall.positions.iter().map(|p| *p + Vec3::new(4.0, 0.0, 0.0))).collect();
    let normals: Vec<Vec3> = wall.normals.iter().chain(wall.normals.iter()).copied().collect();
    let uvs: Vec<Vec2> = wall.uvs.iter().chain(wall.uvs.iter()).copied().collect();
    let indices: Vec<u32> = wall.indices.iter().copied().chain(wall.indices.iter().map(|index| index + vertices_per_wall)).collect();
    Mesh::from_parts(positions, Some(normals), uvs, indices, "two walls").unwrap()
}

/// Viewport pixel of world `point`
fn screen(session: &Session, point: Vec3) -> Vec2 {
    let ndc = session.camera.project(point, 1.0).unwrap();
    Vec2::new((ndc.x * 0.5 + 0.5) * VIEWPORT, (0.5 - ndc.y * 0.5) * VIEWPORT)
}

/// Is the composite base color at the texel of UV `uv` the painted red?
fn red_at_uv(session: &Session, uv: Vec2) -> bool {
    let color = session.caches[0].composite.value(Channel::BaseColor, (uv.x * TEXTURE_SIZE) as u32, (uv.y * TEXTURE_SIZE) as u32);
    color[0] > 0.85 && color[1] < 0.15
}

#[test]
fn a_stroke_on_either_part_sharing_uvs_paints_the_shared_texels() {
    let mut session = session(two_walls_sharing_uvs());
    assert!(session.caches[0].gbuf.overlaps > 0, "both walls cover the same texels");

    // Stroke each wall at a different UV so each stroke supplies its own paint
    for point in [Vec3::new(-0.5, 0.0, 0.0), Vec3::new(4.5, 0.0, 0.0)] {
        let pixel = screen(&session, point);
        let hit = session.pick(pixel, session.viewport).unwrap();
        execute(&mut session, "tool.stroke", &json!({"points": [[pixel.x, pixel.y]]})).unwrap();
        session.update();

        assert!(red_at_uv(&session, hit.uv), "a stroke at {point} paints its texel");
    }
}

#[test]
fn overlapping_world_strokes_start_the_brush_device() {
    let mut session = session(two_walls_sharing_uvs());
    let device_starts = Arc::new(AtomicUsize::new(0));
    session.brush_device = Some(BrushBackend { device: Arc::new(BrushStartCounter(device_starts.clone())), surface: Arc::downgrade(&session.caches[0].gbuf) });
    let other_wall = if owner_is_first_wall(&session) { Vec3::new(4.5, 0.0, 0.0) } else { Vec3::new(-0.5, 0.0, 0.0) };
    let pixel = screen(&session, other_wall);

    execute(&mut session, "tool.stroke", &json!({"points": [[pixel.x, pixel.y]]})).unwrap();
    session.update();

    assert_eq!(device_starts.load(Ordering::Relaxed), 1, "the device paints every surface sharing a texel, so it starts a shared-UV world stroke");
    assert!(red_at_uv(&session, wall_uv(other_wall)), "the refusing test device leaves the stroke to the CPU");

    execute(&mut session, "tool.strokeUv", &json!({"points": [[0.5, 0.5]]})).unwrap();

    assert_eq!(device_starts.load(Ordering::Relaxed), 2, "texture-space strokes use the device too");
}

/// The UV a wall point maps to: wall UVs run (x + 1) / 2 on the first wall, (x - 3) / 2 on the
/// second (shifted 4 along X), and (1 - y) / 2 down the wall.
fn wall_uv(point: Vec3) -> Vec2 {
    let shift = if point.x > 2.0 { -3.0 } else { 1.0 };
    Vec2::new((point.x + shift) / 2.0, (1.0 - point.y) / 2.0)
}

/// Which of the two walls owns the texels in the G-buffer: the first wall's triangles are the
/// first half of the mesh's triangle indices.
fn owner_is_first_wall(session: &Session) -> bool {
    let gbuf = &session.caches[0].gbuf;
    let half = (session.mesh.triangle_count() / 2) as u32;
    let middle = (TEXTURE_SIZE as usize / 2) * gbuf.width as usize + gbuf.width as usize / 2;
    gbuf.tri[middle] < half
}

/// A closed, filled 3D path drawn over a wall must fill the texels that wall's surface maps
/// to, whether or not that wall owns them in the G-buffer.
#[test]
fn a_closed_filled_3d_path_over_either_part_sharing_uvs_paints_the_shared_texels() {
    let mut session = session(two_walls_sharing_uvs());
    assert!(session.caches[0].gbuf.overlaps > 0, "both walls cover the same texels");

    let first = Vec3::new(-0.5, 0.0, 0.0);
    let second = Vec3::new(4.5, 0.0, 0.0);
    let (owner, other) = if owner_is_first_wall(&session) { (first, second) } else { (second, first) };

    // Start with the non-owner so its result cannot come from an earlier path
    for point in [other, owner] {
        let rect = [point + Vec3::new(-0.4, -0.5, 0.0), point + Vec3::new(0.4, -0.5, 0.0), point + Vec3::new(0.4, 0.5, 0.0), point + Vec3::new(-0.4, 0.5, 0.0)];
        let pixels: Vec<[f64; 2]> = rect
            .iter()
            .map(|p| {
                let s = screen(&session, *p);
                [s.x as f64, s.y as f64]
            })
            .collect();
        let report =
            execute(&mut session, "tool.path", &json!({"points": pixels, "corners": [true, true, true, true], "closed": true, "fill": true, "commit": true}))
                .unwrap();
        session.update();

        let tiles = report["committed"]["filledTiles"].as_u64().unwrap_or(0);
        assert!(tiles > 0, "the filled path over {point} fills tiles: {report}");
        assert!(red_at_uv(&session, wall_uv(point)), "a closed filled 3D path over {point} paints the texel at {:?}", wall_uv(point));
    }
}

/// A polygon fill clicked on a part that shares UVs but does not own the texels must fill the
/// texels its triangles cover.
#[test]
fn a_polygon_fill_on_a_part_sharing_uvs_fills_the_texels_it_covers() {
    let mut session = session(two_walls_sharing_uvs());
    assert!(session.caches[0].gbuf.overlaps > 0, "both walls cover the same texels");

    let first = Vec3::new(-0.5, 0.0, 0.0);
    let second = Vec3::new(4.5, 0.0, 0.0);
    let other = if owner_is_first_wall(&session) { second } else { first };

    let pixel = screen(&session, other);
    let hit = session.pick(pixel, session.viewport).unwrap();

    session.polygon_fill(pixel, session.viewport).unwrap();
    session.update();

    assert!(red_at_uv(&session, hit.uv), "a polygon fill clicked at {other} paints the texel at {:?}", hit.uv);
}

#[test]
fn a_world_stencil_samples_the_hit_wall_for_preview_and_commit() {
    for projection in [false, true] {
        let mut mesh = two_walls_sharing_uvs();
        let indices_per_wall = mesh.indices.len() / 2;
        mesh.indices.rotate_left(indices_per_wall);
        let mut session = session(mesh);
        let pixel = screen(&session, Vec3::new(4.5, 0.0, 0.0));
        let hit = session.pick(pixel, session.viewport).unwrap();
        let image = image::RgbaImage::from_fn(16, 16, |x, _| {
            let rgba = if x < 8 {
                [0, 0, 0, 0]
            } else if projection {
                [255, 0, 0, 255]
            } else {
                [255; 4]
            };
            image::Rgba(rgba)
        });
        let mut png = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let name = session.import_resource_bytes("stencil.png", png).unwrap();

        if projection {
            execute(&mut session, "tool.select", &json!({"tool": "projection"})).unwrap();
            execute(&mut session, "tool.material", &json!({"channel": "baseColor", "color": [0.0, 1.0, 0.0]})).unwrap();
        }
        execute(&mut session, "tool.stencil", &json!({"image": name, "scale": 1.0, "tile": false})).unwrap();
        let device_starts = Arc::new(AtomicUsize::new(0));
        session.brush_device =
            Some(BrushBackend { device: Arc::new(BrushStartCounter(device_starts.clone())), surface: Arc::downgrade(&session.caches[0].gbuf) });
        session.begin_stroke(pixel, session.viewport, 1.0).unwrap();
        session.update();

        // The device samples a stencil at the owner surface only
        assert_eq!(device_starts.load(Ordering::Relaxed), 0, "a shared-UV stencil stroke stays on the CPU, projection={projection}");

        assert!(red_at_uv(&session, hit.uv), "live preview on the hit wall, projection={projection}");

        session.end_stroke().unwrap();
        session.update();

        assert!(red_at_uv(&session, hit.uv), "committed stencil on the hit wall, projection={projection}");
    }
}

#[test]
fn a_path_with_a_hidden_point_starts_the_brush_device() {
    let mut session = session(primitives::sphere(1.0, 48, 24));
    assert!(!session.caches[0].gbuf.shared_surfaces);
    let device_starts = Arc::new(AtomicUsize::new(0));
    session.brush_device = Some(BrushBackend { device: Arc::new(BrushStartCounter(device_starts.clone())), surface: Arc::downgrade(&session.caches[0].gbuf) });
    execute(&mut session, "tool.path", &json!({"points": [[180, 200], [220, 200]], "commit": true})).unwrap();
    let visible_starts = device_starts.load(Ordering::Relaxed);
    assert!(visible_starts > 0, "an entirely visible path can use the brush device");

    let far_point = Vec3::NEG_Z;
    session.tool.path.points = vec![far_point];
    execute(&mut session, "tool.path", &json!({"commit": true})).unwrap();

    // The device skips the view test for the hidden point's surface samples, as the CPU does
    assert_eq!(device_starts.load(Ordering::Relaxed), visible_starts + 1, "a path with a hidden point starts the brush device");
    session.camera.set_angles(std::f32::consts::PI, 0.0);
    let hit = session.pick(screen(&session, far_point), session.viewport).unwrap();
    assert!(red_at_uv(&session, hit.uv), "the stroke the refusing test device leaves to the CPU paints the far point");
}
