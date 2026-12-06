use texturecraft_core::{Channel, EffectKind, LayerId, Project};

use super::{Operation, channel_slot};

pub(super) const BEGIN_GROUP: u32 = 200;
pub(super) const END_GROUP: u32 = 201;

/// The bit of a BEGIN_GROUP's `ids[3]` (beside its END_GROUP's operation) that draws the folder
/// whole for a flatten probe: its mask still publishes its anchor points, but counts as 1
/// (`OPEN_GROUP` in WGSL)
pub(super) const OPEN_GROUP: u32 = 0x8000_0000;

#[path = "composite_group/group_plan.rs"]
mod group_plan;
#[path = "composite_group/stack_work.rs"]
mod stack_work;

pub(super) use group_plan::GroupPlan;
pub(super) use stack_work::StackWork;

pub(super) fn is_group(op: &Operation) -> bool {
    matches!(op.ids[1], BEGIN_GROUP | END_GROUP)
}

/// Children still publish their anchors where the enclosing group does not draw.
pub(super) fn children_publish_anchors(project: &Project, children: &[LayerId], depth: usize) -> bool {
    if depth > texturecraft_core::project::MAX_DEPTH {
        return false;
    }

    children.iter().any(|&id| {
        if !project.layers.get(&id).is_some_and(|layer| layer.visible) {
            return false;
        }

        let Some(layer) = project.content_layer(id) else { return false };
        let mask = project.layers.get(&project.mask_owner(id)).and_then(|owner| owner.mask.as_ref()).filter(|mask| mask.enabled);
        layer.content_effects.iter().chain(mask.into_iter().flat_map(|mask| &mask.effects)).any(|eff| eff.visible && matches!(eff.kind, EffectKind::Anchor))
            || children_publish_anchors(project, layer.children(), depth + 1)
    })
}
