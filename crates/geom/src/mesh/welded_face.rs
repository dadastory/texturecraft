use glam::{DVec3, Vec3};

use super::SAME_NORMAL_MIN_COSINE;

pub(super) struct WeldedFace {
    pub(super) source_corner: usize,
    pub(super) neighbours: [u32; 2],
    pub(super) area: Vec3,
    pub(super) direction: Vec3,
    pub(super) representative: usize,
    pub(super) opposite_side: Option<bool>,
}

impl WeldedFace {
    pub(super) fn side_across_edge(&self, other: &Self, positions_at: &impl Fn(usize) -> [Vec3; 3]) -> Option<bool> {
        // Require a turn of at least 120 degrees to split a noncoplanar overlap
        const OPPOSITE_SIDE_COSINE: f32 = -0.5;

        let cosine = self.direction.dot(other.direction);

        // Coplanar overlaps can use either winding along an edge when triangulations differ
        if directions_are_coplanar(self.direction, other.direction, cosine) {
            return Some(cosine < 0.0);
        }

        let [next, previous] = self.neighbours;
        let [other_next, other_previous] = other.neighbours;
        let shares_next_edge = next == other_previous;
        let shares_previous_edge = previous == other_next;

        // Opposite winding along one shared edge continues the sheet around a bend
        if shares_next_edge != shares_previous_edge {
            if cosine > -SAME_NORMAL_MIN_COSINE {
                return Some(false);
            }

            // A rounded card can look like a nearly closed fold along its boundary
            let [corner, next, previous] = positions_at(self.source_corner);
            let [other_corner, other_next, other_previous] = positions_at(other.source_corner);
            let (edge, other_edge, third, other_third) =
                if shares_next_edge { (next, other_previous, previous, other_next) } else { (previous, other_next, next, other_previous) };

            // Snapping can join nearby edges that do not share a geometric line
            return Some(corner == other_corner && edge == other_edge && plane_matches_within_position_precision([corner, edge, third, other_third]));
        }

        (cosine <= OPPOSITE_SIDE_COSINE).then_some(true)
    }
}

pub(super) fn triangle_area(positions: [Vec3; 3]) -> Vec3 {
    // Preserve the direction through cancellation on thin faces
    let [a, b, c] = positions.map(|position| position.as_dvec3());
    (b - a).cross(c - a).as_vec3()
}

pub(super) fn directions_are_coplanar(anchor: Vec3, direction: Vec3, cosine: f32) -> bool {
    // Allow for rounding when normalizing the same plane from different corners
    const UNIT_DIRECTION_TOLERANCE: f32 = 8.0 * f32::EPSILON;

    let aligned = if cosine < 0.0 { -anchor } else { anchor };
    cosine.abs() >= SAME_NORMAL_MIN_COSINE && direction.abs_diff_eq(aligned, UNIT_DIRECTION_TOLERANCE)
}

fn plane_matches_within_position_precision(positions: [Vec3; 4]) -> bool {
    let [a, b, c, d] = positions.map(|position| position.as_dvec3());
    let (ab, ac, ad) = (b - a, c - a, d - a);
    let plane = ab.cross(ac);
    let volume = plane.dot(ad).abs();

    // The opposite face's area vector gives the volume sensitivity at each corner
    let sensitivities = [(c - b).cross(d - b), ac.cross(ad), ad.cross(ab), plane];

    // Estimate volume uncertainty to first order from each coordinate's rounding radius
    let volume_uncertainty = positions
        .into_iter()
        .zip(sensitivities)
        .map(|(position, sensitivity)| {
            let radius = DVec3::from_array(position.to_array().map(coordinate_rounding_radius));
            radius.dot(sensitivity.abs())
        })
        .sum::<f64>();

    volume <= volume_uncertainty
}

fn coordinate_rounding_radius(coordinate: f32) -> f64 {
    let magnitude = coordinate.abs();
    let next = magnitude.next_up();

    // Use the larger adjacent spacing and use the inward step at f32::MAX
    let spacing = if next.is_finite() { next - magnitude } else { magnitude - magnitude.next_down() };
    f64::from(spacing) / 2.0
}
