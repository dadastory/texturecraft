use texturecraft_geom::glam::Vec3;
use texturecraft_paint::Stamp;

use super::{DabValues, octahedron_decode, span::Span, tangent_from_turn};

/// Reads packed numbers in turn.
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
    offset: u64,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(blob: &'a [u8]) -> Self {
        Self { rest: blob, offset: 0 }
    }

    pub(crate) fn span(&mut self, span: Span, item_bytes: usize) -> Option<Self> {
        // The writer appends lists in operation order, so each byte belongs to one list
        if span.at != self.offset {
            return None;
        }

        let length = usize::try_from(span.count).ok()?.checked_mul(item_bytes)?;
        let (bytes, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        self.offset += length as u64;
        Some(Self::new(bytes))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub(crate) fn items<T>(mut self, item_bytes: usize, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.rest.len() / item_bytes;
        (0..count).map(|_| read(&mut self)).collect()
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (bytes, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*bytes)
    }

    pub(crate) fn f32(&mut self) -> Option<f32> {
        self.bytes().map(f32::from_le_bytes)
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    pub(crate) fn world_dab(&mut self, (flow, hardness, depth, seed): DabValues) -> Option<Stamp> {
        let center = Vec3::new(self.f32()?, self.f32()?, self.f32()?);
        let radius = self.f32()?;
        let normal = octahedron_decode([self.u16()?, self.u16()?]);
        let tangent = tangent_from_turn(normal, self.u16()?);
        Some(Stamp { center, normal, tangent, bitangent: normal.cross(tangent), radius, flow, hardness, depth, seed, source: None })
    }
}
