use super::TileImage;

/// Live brush coverage for the temporary mask (never written into document layers).
pub struct QuickMaskStroke<'a> {
    pub alpha: &'a TileImage,
    pub device: Option<&'a dyn crate::brush_device::DeviceStroke>,
    pub opacity: f32,
    pub erase: bool,
}
