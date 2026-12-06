//! Browser assets downloaded with the application and consumed by the existing UI.

use std::sync::{Mutex, OnceLock};

struct WebAssets {
    icon_font: Vec<u8>,
    studio_hdr: Mutex<Option<Vec<u8>>>,
}

static ASSETS: OnceLock<WebAssets> = OnceLock::new();

/// Installs the icon face and any available studio HDR before egui creates its first frame.
pub fn install(icon_font: Vec<u8>, studio_hdr: Option<Vec<u8>>) {
    ASSETS.get_or_init(|| WebAssets { icon_font, studio_hdr: Mutex::new(studio_hdr) });
}

pub(crate) fn icon_font() -> Option<&'static [u8]> {
    Some(&ASSETS.get()?.icon_font)
}

pub(crate) fn take_studio() -> Option<Vec<u8>> {
    ASSETS.get()?.studio_hdr.lock().ok()?.take()
}
