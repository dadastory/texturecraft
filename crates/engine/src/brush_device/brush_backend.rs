use super::{Arc, BrushDevice, UvGBuffer, Weak};

pub struct BrushBackend {
    pub device: Arc<dyn BrushDevice>,
    pub surface: Weak<UvGBuffer>,
}
