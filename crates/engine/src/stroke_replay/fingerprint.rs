use texturecraft_geom::Mesh;
use texturecraft_texel::TileImage;

struct Fingerprint(u64);

impl Fingerprint {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(0x100_0000_01b3);
    }

    fn floats(&mut self, values: impl IntoIterator<Item = f32>) {
        for value in values {
            self.add(u64::from(value.to_bits()));
        }
    }
}

/// Identifies the fallback raster on disk. If another reader edits raster pixels while
/// preserving unknown zip entries, its newer raster must win.
pub(super) fn fingerprint(image: &TileImage) -> u64 {
    let mut hash = Fingerprint::new();
    hash.add(u64::from(image.width()));
    hash.add(u64::from(image.height()));
    hash.add(image.comps() as u64);
    for (x, y) in image.allocated() {
        hash.add(u64::from(x));
        hash.add(u64::from(y));
        if let Some(tile) = image.tile(x, y) {
            for &value in tile {
                hash.add(u64::from(value));
            }
        }
    }
    hash.0
}

/// Position, shading normal, UV and material ownership determine same-mesh world replay.
pub(super) fn mesh_fingerprint(mesh: &Mesh) -> u64 {
    let mut hash = Fingerprint::new();
    for count in [mesh.positions.len(), mesh.normals.len(), mesh.uvs.len(), mesh.indices.len(), mesh.submeshes.len()] {
        hash.add(count as u64);
    }
    hash.floats(mesh.positions.iter().flat_map(|vertex| vertex.to_array()));
    hash.floats(mesh.normals.iter().flat_map(|normal| normal.to_array()));
    hash.floats(mesh.uvs.iter().flat_map(|uv| uv.to_array()));
    for &index in &mesh.indices {
        hash.add(u64::from(index));
    }
    for range in &mesh.submeshes {
        hash.add(u64::from(range.start));
        hash.add(u64::from(range.count));
        hash.add(range.material as u64);
    }
    hash.0
}
