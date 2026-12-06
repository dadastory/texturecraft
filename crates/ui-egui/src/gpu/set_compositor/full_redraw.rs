use super::{Arc, CompositeProgram, LayerId};

pub(super) struct FullRedraw {
    pub(super) selection: Option<LayerId>,
    pub(super) program: Arc<CompositeProgram>,
    pub(super) job: Arc<std::sync::Mutex<texturecraft_render::renderer::MaterialRedraw>>,
}
