use super::{Arc, CompositeKey, LayerId, LitEnvironment, LowerBoundary, Session, StackKey};

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct GpuBelow {
    pub(super) layer: LayerId,
    pub(super) boundary: LowerBoundary,
    pub(super) view: CompositeKey,
    pub(super) stroke: Option<u64>,
    pub(super) environment: LitEnvironment,
    pub(super) stack: StackKey,
    pub(super) identity: Arc<()>,
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuBelow {
    pub(super) fn refresh(previous: Option<Self>, session: &Session, ts: usize, view: CompositeKey) -> Option<Self> {
        let project = &session.doc.project;
        let layer = session.selected_layer()?;
        let owner = project.content_layer(layer)?;

        let same_view = |cache: &Self| cache.layer == layer && cache.view.mesh == view.mesh && cache.view.size == view.size && cache.view.shift == view.shift;
        let previous = previous.filter(same_view);
        if previous.as_ref().is_some_and(|cache| cache.view.revision == view.revision && cache.environment.matches(session)) {
            return previous;
        }

        let boundary = LowerBoundary::for_layer(project, ts, layer)?;
        let roots = boundary.expanded.as_deref().unwrap_or(&project.texture_sets[ts].stack);
        let lower = &roots[..boundary.first];
        let dependencies = project.render_tree(lower);
        if dependencies.contains(&owner.id) || dependencies.contains(&project.mask_owner(layer)) {
            return None;
        }

        let stack = super::super::underlay::stack_key(session, ts, lower)?;
        let mut current = Self { layer, boundary, view, stroke: None, environment: LitEnvironment::of(session), stack, identity: Arc::default() };
        if let Some(previous) = previous.filter(|cache| cache.stack == current.stack) {
            current.identity = previous.identity;
            current.stroke = previous.stroke;
        }
        Some(current)
    }
}
