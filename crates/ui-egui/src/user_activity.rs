//! Whether the user is working: painting, committing a stroke, dragging a slider, gizmo or the
//! view, typing, or giving any input within the last moment. Preview and thumbnail work (shelf and
//! orb previews, layer thumbnails, material overviews, shelf pipeline warmup) starts only while
//! this is clear, after the user's action and never during it. Work already submitted finishes.
//! The flag is shared with the worker threads that wait on it (`Thumbs`, the GPU warmup), so it is
//! an atomic the UI thread writes once per frame ([`ActivityClock::frame`]) and workers only read.

use std::sync::atomic::{AtomicBool, Ordering};

/// After the last input an edit keeps settling this long before previews start
const SETTLE_SECONDS: f64 = 0.3;

/// The flag preview work checks before it starts anything
#[derive(Default)]
pub(crate) struct UserActivity {
    active: AtomicBool,
}

impl UserActivity {
    pub(crate) fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(crate) fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Release);
    }

    /// Wait on a worker thread until the user is idle and check cancellation before returning
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn wait_until_idle(&self, cancel: Option<&AtomicBool>) -> bool {
        while self.is_active() {
            if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
                return false;
            }

            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Cancellation and the transition to idle can both occur during the last sleep
        !cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
    }
}

mod activity_clock;
pub(crate) use activity_clock::ActivityClock;

/// Input the user gave, as opposed to a hovering pointer or a window or system change
fn is_user_input(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Copy
            | Event::Cut
            | Event::Paste(_)
            | Event::PasteImage(_)
            | Event::MiddleClickPaste { .. }
            | Event::Text(_)
            | Event::Key { .. }
            | Event::PointerButton { .. }
            | Event::Zoom(_)
            | Event::Rotate(_)
            | Event::Touch { .. }
            | Event::MouseWheel { .. }
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn an_idle_preview_wait_still_honours_cancellation() {
        let activity = UserActivity::default();
        let cancelled = AtomicBool::new(true);

        assert!(!activity.wait_until_idle(Some(&cancelled)));
        assert!(activity.wait_until_idle(None));
    }
}
