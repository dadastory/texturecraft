use super::Mesh;

#[derive(Debug, Default)]
pub(super) struct GeometryMasks {
    pub(super) parts: Vec<Vec<String>>,
    pub(super) words: Vec<u32>,
    pub(super) stride: usize,
}

impl GeometryMasks {
    /// Zero allows every part. A passthrough folder restricts every child to its own allowed parts.
    pub(super) fn register(&mut self, inherited: u32, own: Option<&[String]>) -> u32 {
        let Some(own) = own else { return inherited };
        let mut names = match inherited.checked_sub(1).and_then(|index| self.parts.get(index as usize)) {
            Some(parent) => own.iter().filter(|name| parent.binary_search(name).is_ok()).cloned().collect(),
            None => own.to_vec(),
        };
        names.sort_unstable();
        names.dedup();
        if let Some(index) = self.parts.iter().position(|mask| *mask == names) {
            return index as u32 + 1;
        }

        self.parts.push(names);
        self.parts.len() as u32
    }

    pub(super) fn resolve(&mut self, mesh: &Mesh) {
        if self.parts.is_empty() {
            return;
        }

        let triangles = mesh.triangle_count();
        self.stride = triangles.div_ceil(32).max(1);
        self.words.clear();
        self.words.resize(self.parts.len() * self.stride, u32::MAX);
        let parts = &mesh.submeshes;
        let ordered = parts.windows(2).all(|pair| pair[0].start.saturating_add(pair[0].count) <= pair[1].start);
        for (names, row) in self.parts.iter().zip(self.words.chunks_exact_mut(self.stride)) {
            if ordered {
                for part in parts.iter().filter(|part| names.binary_search(&part.name).is_err()) {
                    let first = part.start.div_ceil(3) as usize;
                    let end = (part.start.saturating_add(part.count).div_ceil(3) as usize).min(triangles);
                    if first >= end {
                        continue;
                    }

                    for (index, word) in row.iter_mut().enumerate().take(end.div_ceil(32)).skip(first / 32) {
                        let start_bit = first.saturating_sub(index * 32);
                        let end_bit = (end - index * 32).min(32);
                        *word &= !((u32::MAX << start_bit) & (u32::MAX >> (32 - end_bit)));
                    }
                }
            } else {
                // Match the CPU's lookup even for overlapping or out-of-order submeshes
                for triangle in 0..triangles {
                    let first = triangle as u32 * 3;
                    let holds = |index: usize| parts.get(index).is_some_and(|part| part.start <= first && first < part.start.saturating_add(part.count));
                    let part = parts
                        .partition_point(|part| part.start <= first)
                        .checked_sub(1)
                        .filter(|index| holds(*index))
                        .or_else(|| (0..parts.len()).find(|index| holds(*index)));
                    if part.and_then(|index| parts.get(index)).is_some_and(|part| names.binary_search(&part.name).is_err()) {
                        row[triangle / 32] &= !(1 << (triangle % 32));
                    }
                }
            }
        }
    }
}
