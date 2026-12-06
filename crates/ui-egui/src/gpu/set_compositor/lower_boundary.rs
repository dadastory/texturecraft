use super::LayerId;

/// The same draw order is used for warming, foreground draws and a hybrid underlay.
/// Plain folders pass their children straight through. A masked or transformed
/// folder stays in the foreground as a unit so its compositing state is preserved.
#[cfg(not(target_arch = "wasm32"))]
pub(in super::super) struct LowerBoundary {
    pub(in super::super) layer: LayerId,
    pub(in super::super) first: usize,
    pub(in super::super) expanded: Option<Vec<LayerId>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl LowerBoundary {
    pub(in super::super) fn for_layer(project: &texturecraft_engine::core::Project, ts: usize, selected: LayerId) -> Option<Self> {
        use texturecraft_engine::core::{BlendMode, LayerKind};
        let set = project.texture_sets.get(ts)?;
        if let Some(first) = set.stack.iter().position(|&id| id == selected) {
            return (first > 0).then_some(Self { layer: selected, first, expanded: None });
        }

        let mut path = vec![selected];
        let mut at = selected;
        while !set.stack.contains(&at) {
            if path.len() > texturecraft_engine::core::project::MAX_DEPTH {
                return None;
            }

            let (owner, parent, _) = project.locate(at)?;
            if owner != ts {
                return None;
            }

            at = parent?;
            path.push(at);
        }

        let mut expanded = None;
        for &id in path.iter().rev() {
            let stack = expanded.as_deref().unwrap_or(&set.stack[..]);
            let first = stack.iter().position(|&layer| layer == id)?;
            let layer = project.layers.get(&id)?;

            // Folder compositing uses mask and opacity, with Disable contributing no children
            if id != selected
                && let LayerKind::Group { children, contents, .. } = &layer.kind
                && layer.visible
                && contents.is_none()
                && layer.mask.is_none()
                && layer.geometry_mask.is_none()
                && layer.content_effects.is_empty()
                && set.channels.iter().all(|(channel, _)| layer.blend(*channel).is_some_and(|blend| blend.mode != BlendMode::Disable && blend.opacity == 1.0))
            {
                expanded.get_or_insert_with(|| set.stack.clone()).splice(first..=first, children.iter().copied());
            } else {
                return (first > 0).then_some(Self { layer: id, first, expanded });
            }
        }

        None
    }
}
