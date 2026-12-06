use texturecraft_core::{BlendMode, Channel, LayerId, Project};

use super::flatten_probe::insert_copy;

/// Selects the layers and holding folders drawn by a flatten probe
pub(super) struct ProbeStack<'a> {
    pub(super) holding: &'a [LayerId],
    pub(super) shown: &'a [LayerId],
    /// The target and what draws in its place when it is shown
    pub(super) target: (LayerId, Option<LayerId>),
    pub(super) set_channels: &'a [Channel],
}

impl ProbeStack<'_> {
    /// `list` (a stack or a folder's children) with only what the probe draws: a copy of each
    /// holding folder (drawn whole, listed in `open`), the target's draw, and the shown layers
    pub(super) fn list(&self, project: &mut Project, list: &[LayerId], depth: usize, open: &mut Vec<LayerId>) -> Vec<LayerId> {
        let mut kept = Vec::new();
        for &id in list {
            if self.holding.contains(&id) && depth <= texturecraft_core::project::MAX_DEPTH {
                let Some(mut copy) = project.layers.get(&id).cloned() else { continue };
                let children = self.list(project, copy.children(), depth + 1, open);
                if let texturecraft_core::LayerKind::Group { children: listed, .. } = &mut copy.kind {
                    *listed = children;
                }
                copy.visible = true;
                for &channel in self.set_channels {
                    copy.channels.insert(channel, texturecraft_core::ChannelBlend { mode: BlendMode::Normal, opacity: 1.0 });
                }
                let copy = insert_copy(project, copy);
                open.push(copy);
                kept.push(copy);
            } else if id == self.target.0 {
                kept.extend(self.target.1);
            } else if self.shown.contains(&id) {
                kept.push(id);
            }
        }
        kept
    }
}
