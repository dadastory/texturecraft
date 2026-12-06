use std::collections::HashMap;

use glam::Vec3;

use super::{
    area_direction,
    welded_face::{WeldedFace, directions_are_coplanar},
};

#[derive(Clone, Default)]
struct WeldedNormal {
    anchor_direction: Vec3,
    sums: [Vec3; 2],
    has_tilted_face: bool,
    has_wide_angle: bool,
    has_opposing_face: bool,
}

impl WeldedNormal {
    fn accumulate_by_direction(&mut self, area: Vec3, direction: Vec3) -> usize {
        if self.anchor_direction == Vec3::ZERO {
            self.anchor_direction = direction;
        }

        let cosine = self.anchor_direction.dot(direction);
        let coplanar = directions_are_coplanar(self.anchor_direction, direction, cosine);
        let opposite = cosine < 0.0;

        // Faces within 45 degrees of the anchor cannot oppose one another
        self.has_wide_angle |= cosine < std::f32::consts::FRAC_1_SQRT_2;
        self.has_tilted_face |= !coplanar;
        self.has_opposing_face |= coplanar && opposite;

        let side = usize::from(opposite);
        self.sums[side] += area;
        side
    }

    fn needs_connectivity(&self) -> bool {
        // A common plane already fixes the two sides even when triangulations differ
        self.has_tilted_face && self.has_wide_angle
    }

    fn sum_for(&self, incident_sides: [bool; 2]) -> Option<Vec3> {
        if !self.has_opposing_face {
            return Some(self.sums[0] + self.sums[1]);
        }

        match incident_sides {
            // A shared index can store only one normal for its incident faces
            [true, true] => None,
            [false, true] => Some(self.sums[1]),
            [_, false] => Some(self.sums[0]),
        }
    }
}

pub(super) fn smooth_welded_normals(
    positions: &[Vec3],
    welded_vertices: &[u32],
    welded_count: usize,
    triangles: &[[u32; 3]],
    face_at: impl Fn([u32; 3]) -> Option<([usize; 3], Vec3)>,
) -> Vec<Vec3> {
    let mut vertex_normals = vec![Vec3::ZERO; welded_vertices.len()];
    let mut incident_sides = vec![[false; 2]; welded_vertices.len()];
    let mut welded_normals = vec![WeldedNormal::default(); welded_count];

    for (indices, area) in triangles.iter().copied().filter_map(&face_at) {
        let Some(direction) = area_direction(area) else {
            continue;
        };

        for index in indices {
            let weld = welded_vertices[index] as usize;
            let side = welded_normals[weld].accumulate_by_direction(area, direction);
            incident_sides[index][side] = true;
            vertex_normals[index] += area;
        }
    }

    if welded_normals.iter().any(WeldedNormal::needs_connectivity) {
        resolve_connected_sides(positions, welded_vertices, triangles, &face_at, &mut welded_normals, &mut incident_sides);
    }

    for ((&weld, normal), sides) in welded_vertices.iter().zip(&mut vertex_normals).zip(incident_sides) {
        let welded_sum = welded_normals[weld as usize].sum_for(sides);
        *normal = welded_sum.and_then(area_direction).or_else(|| area_direction(*normal)).unwrap_or(Vec3::Y);
    }

    vertex_normals
}

fn resolve_connected_sides(
    positions: &[Vec3],
    welded_vertices: &[u32],
    triangles: &[[u32; 3]],
    face_at: &impl Fn([u32; 3]) -> Option<([usize; 3], Vec3)>,
    welded_normals: &mut [WeldedNormal],
    incident_sides: &mut [[bool; 2]],
) {
    // Small fans are cheaper to walk directly than to index for duplicate faces
    const MAX_DIRECT_FACE_COUNT: usize = 16;

    let source_indices = triangles.as_flattened();

    // Only faces whose three indices passed face_at validation reach this lookup
    let positions_at = |corner: usize| {
        let triangle = triangles[corner / 3];
        let first = corner % 3;
        [first, (first + 1) % 3, (first + 2) % 3].map(|index| positions[triangle[index] as usize])
    };
    let weld_at = |index: u32| {
        let weld = *welded_vertices.get(index as usize)? as usize;
        welded_normals[weld].needs_connectivity().then_some(weld)
    };

    let mut offsets = vec![0; welded_normals.len() + 1];
    for weld in source_indices.iter().copied().filter_map(weld_at) {
        offsets[weld] += 1;
    }

    // Reserve one contiguous range per unresolved weld and a final end offset
    let mut corner_count = 0;
    for offset in &mut offsets {
        corner_count += *offset;
        *offset = corner_count;
    }

    // Fill each range backwards so face sums follow the mesh's input order
    let mut corners = vec![0; corner_count];
    for (corner, &index) in source_indices.iter().enumerate().rev() {
        let Some(weld) = weld_at(index) else {
            continue;
        };

        offsets[weld] -= 1;
        corners[offsets[weld]] = corner;
        incident_sides[index as usize] = [false; 2];
    }

    let mut faces = Vec::new();
    let mut representatives = Vec::new();
    let mut representative_by_face = HashMap::new();
    let mut edges = Vec::new();
    let mut pending = Vec::new();
    let mut connected = Vec::new();

    for (welded_normal, range) in welded_normals.iter_mut().zip(offsets.windows(2)) {
        let group = &corners[range[0]..range[1]];
        if group.is_empty() {
            continue;
        }

        faces.clear();
        representatives.clear();
        let find_duplicates = group.len() > MAX_DIRECT_FACE_COUNT;
        if find_duplicates {
            representative_by_face.clear();
        }

        for &corner in group {
            let triangle = triangles[corner / 3];
            let corner_in_triangle = corner % 3;

            let Some((indices, area)) = face_at(triangle) else {
                continue;
            };

            let Some(direction) = area_direction(area) else {
                continue;
            };

            let neighbours = [indices[(corner_in_triangle + 1) % 3], indices[(corner_in_triangle + 2) % 3]].map(|index| welded_vertices[index]);

            let face_index = faces.len();
            let representative = if find_duplicates {
                // Snapped neighbours can match even when the face directions differ
                let direction_bits = direction.to_array().map(|component| if component == 0.0 { 0 } else { component.to_bits() });
                *representative_by_face.entry((neighbours, direction_bits)).or_insert(face_index)
            } else {
                face_index
            };

            if representative == face_index {
                representatives.push(face_index);
            }

            faces.push(WeldedFace { source_corner: corner, neighbours, area, direction, representative, opposite_side: None });
        }

        welded_normal.has_opposing_face |= classify_sides(&mut faces, &representatives, &mut edges, &mut pending, &mut connected, &positions_at);
        if !welded_normal.has_opposing_face {
            continue;
        }

        // Sum every source corner even when several share one classification
        welded_normal.sums = [Vec3::ZERO; 2];
        for face in &faces {
            let side = usize::from(faces[face.representative].opposite_side == Some(true));
            welded_normal.sums[side] += face.area;
            incident_sides[source_indices[face.source_corner] as usize][side] = true;
        }
    }
}

fn classify_sides(
    faces: &mut [WeldedFace],
    representatives: &[usize],
    edges: &mut Vec<(u32, usize)>,
    pending: &mut Vec<usize>,
    connected: &mut Vec<usize>,
    positions_at: &impl Fn(usize) -> [Vec3; 3],
) -> bool {
    edges.clear();
    edges.extend(representatives.iter().flat_map(|&index| faces[index].neighbours.map(|neighbour| (neighbour, index))));
    edges.sort_unstable();

    let mut has_opposing_face = false;
    let mut remaining = representatives.len();
    for &seed in representatives {
        if faces[seed].opposite_side.is_some() {
            continue;
        }

        // Use the direction fallback after earlier components have exhausted their plane matches
        faces[seed].opposite_side = Some(disconnected_side(faces[0].direction, faces[seed].direction));
        connected.clear();
        has_opposing_face |= propagate_edges(faces, edges, pending, connected, seed, positions_at);

        // Any member can match a disconnected sheet even when the seeds are perpendicular
        let mut cursor = 0;
        while connected.len() < remaining && cursor < connected.len() {
            let face = &faces[connected[cursor]];
            let (direction, side) = (face.direction, face.opposite_side == Some(true));
            cursor += 1;

            for &candidate in representatives {
                if faces[candidate].opposite_side.is_some() {
                    continue;
                }

                let candidate_direction = faces[candidate].direction;
                let cosine = direction.dot(candidate_direction);
                if !directions_are_coplanar(direction, candidate_direction, cosine) {
                    continue;
                }

                let opposite = cosine < 0.0;
                faces[candidate].opposite_side = Some(side ^ opposite);
                has_opposing_face |= opposite;
                has_opposing_face |= propagate_edges(faces, edges, pending, connected, candidate, positions_at);
                if connected.len() == remaining {
                    break;
                }
            }
        }

        remaining -= connected.len();
    }

    has_opposing_face
}

fn propagate_edges(
    faces: &mut [WeldedFace],
    edges: &[(u32, usize)],
    pending: &mut Vec<usize>,
    connected: &mut Vec<usize>,
    seed: usize,
    positions_at: &impl Fn(usize) -> [Vec3; 3],
) -> bool {
    let mut has_opposing_face = false;
    pending.push(seed);

    while let Some(index) = pending.pop() {
        connected.push(index);
        let side = faces[index].opposite_side == Some(true);
        for neighbour in faces[index].neighbours {
            let first_edge = edges.partition_point(|&(edge, _)| edge < neighbour);
            for &(_, adjacent) in edges[first_edge..].iter().take_while(|&&(edge, _)| edge == neighbour) {
                if index == adjacent {
                    continue;
                }

                let Some(opposite) = faces[index].side_across_edge(&faces[adjacent], positions_at) else {
                    continue;
                };

                has_opposing_face |= opposite;
                if faces[adjacent].opposite_side.is_none() {
                    faces[adjacent].opposite_side = Some(side ^ opposite);
                    pending.push(adjacent);
                }
            }
        }
    }

    has_opposing_face
}

fn disconnected_side(anchor: Vec3, direction: Vec3) -> bool {
    let cosine = anchor.dot(direction);
    if cosine.abs() <= f32::EPSILON { dominant_component_is_negative(anchor) != dominant_component_is_negative(direction) } else { cosine < 0.0 }
}

fn dominant_component_is_negative(direction: Vec3) -> bool {
    let absolute = direction.abs();
    if absolute.x >= absolute.y && absolute.x >= absolute.z {
        direction.x < 0.0
    } else if absolute.y >= absolute.z {
        direction.y < 0.0
    } else {
        direction.z < 0.0
    }
}
