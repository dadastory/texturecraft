use super::IdleStroke;

/// Starts an idle stroke and notes whether each start's clone or smudge source was left to the
/// GPU compositor; refuses those when `refuse` (a material the GPU compositor cannot take)
pub(super) struct PickupSourceRecorder {
    pub(super) refuse: bool,
    pub(super) composited: std::sync::Mutex<Vec<bool>>,
}

impl crate::brush_device::BrushDevice for PickupSourceRecorder {
    fn start(&self, surface: crate::brush_device::BrushSurface) -> Result<Box<dyn crate::brush_device::DeviceStroke>, crate::gpu_failure::GpuFailure> {
        let composited = surface.smudge.as_ref().is_some_and(|source| source.composited.is_some())
            || surface.clone.as_ref().is_some_and(|source| source.composited.is_some());
        self.composited.lock().unwrap().push(composited);
        if composited && self.refuse {
            return Err(crate::gpu_failure::GpuFailure::Refused(format!("{}a test material", texturecraft_paint::PICKUP_SOURCE_REFUSED)));
        }

        Ok(Box::new(IdleStroke))
    }
}
