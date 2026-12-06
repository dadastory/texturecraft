//! A UV seam side in texel space

use std::ops::Range;

use texturecraft_geom::UvSeamSide;
use texturecraft_geom::glam::Vec2;

/// A seam side in texel space, with its unit normal into the island
pub(crate) struct TexelEdge {
    pub(crate) start: Vec2,
    pub(crate) end: Vec2,
    pub(crate) inward: Vec2,
}

impl TexelEdge {
    pub(crate) fn new(side: UvSeamSide, size: Vec2) -> Option<TexelEdge> {
        let (start, end, interior) = (side.start * size, side.end * size, side.interior * size);
        let normal = (end - start).perp().try_normalize()?;
        let inward = if normal.dot(interior - start) < 0.0 { -normal } else { normal };
        Some(TexelEdge { start, end, inward })
    }

    /// How far along the edge (0..1) and how far outside the island `point` is, when it is beside the edge on the outside
    pub(crate) fn outside(&self, point: Vec2) -> Option<(f32, f32)> {
        let direction = self.end - self.start;
        let along = (point - self.start).dot(direction) / direction.length_squared();
        let outside = self.outside_distance(point);
        ((0.0..=1.0).contains(&along) && outside > 0.0).then_some((along, outside))
    }

    fn outside_distance(&self, point: Vec2) -> f32 {
        -(point - self.start).dot(self.inward)
    }

    /// Clip columns to the exterior distance band using the same rounded distances as `outside`
    pub(crate) fn outside_columns(&self, row: u32, columns: Range<u32>, reach: f32) -> Range<u32> {
        if columns.is_empty() {
            return columns;
        }

        let distance = |column| self.outside_distance(Vec2::new(column as f32 + 0.5, row as f32 + 0.5));
        if self.inward.x == 0.0 {
            let outside = distance(columns.start);
            return if outside > 0.0 && outside <= reach { columns } else { 0..0 };
        }

        // Signed distance is monotone across a row even when adjacent values round to the same distance
        let (start, end) = if self.inward.x < 0.0 {
            let start = first_column_after(columns.clone(), |column| distance(column) <= 0.0);
            (start, first_column_after(start..columns.end, |column| distance(column) <= reach))
        } else {
            let start = first_column_after(columns.clone(), |column| distance(column) > reach);
            (start, first_column_after(start..columns.end, |column| distance(column) > 0.0))
        };
        start..end
    }
}

fn first_column_after(mut columns: Range<u32>, before: impl Fn(u32) -> bool) -> u32 {
    while columns.start < columns.end {
        let middle = columns.start.midpoint(columns.end);
        if before(middle) {
            columns.start = middle + 1;
        } else {
            columns.end = middle;
        }
    }

    columns.start
}

#[cfg(test)]
mod tests {
    use texturecraft_geom::UvSeamSide;
    use texturecraft_geom::glam::Vec2;

    use super::TexelEdge;

    #[test]
    fn a_diagonal_edges_band_spans_every_texel_beside_it_without_scanning_the_rectangle() {
        let size = Vec2::splat(512.0);
        let side = UvSeamSide { triangle: 0, start: Vec2::new(0.05, 0.05), end: Vec2::new(0.95, 0.9), interior: Vec2::new(0.9, 0.1) };
        let edge = TexelEdge::new(side, size).unwrap();
        let reach = 32.0;

        let (mut beside, mut spanned) = (0, 0);
        for y in 0..512u32 {
            let centre_y = y as f32 + 0.5;
            let span = edge.outside_columns(y, 0..512, reach);
            spanned += span.len();
            for x in 0..512 {
                let point = Vec2::new(x as f32 + 0.5, centre_y);
                if edge.outside(point).is_some_and(|(_, outside)| outside <= reach) {
                    beside += 1;
                    assert!(span.contains(&x), "{point} is beside the edge but outside its row's span {span:?}");
                }
            }
        }

        // The diagonal's bounding box holds far more texels than its band
        assert!(beside > 0 && spanned < 512 * 512 / 4, "{spanned} texels spanned for {beside} beside the edge");
    }
}
