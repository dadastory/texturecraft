use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::Window;

mod browser_timer;
use browser_timer::BrowserTimer;

pub(super) struct HistogramSchedule {
    window: Window,
    timer: BrowserTimer,
    _callback: Closure<dyn FnMut()>,
}

impl HistogramSchedule {
    pub(super) fn start(count: impl FnOnce() + 'static) -> Result<Self, String> {
        const MAX_IDLE_DELAY_MS: u32 = 250;
        let window = web_sys::window().ok_or("Histogram scheduling requires a browser window")?;
        let callback = Closure::once(count);
        let handler = callback.as_ref().unchecked_ref();

        // Give Auto a deadline even when the browser has no idle time
        let options = web_sys::IdleRequestOptions::new();
        options.set_timeout(MAX_IDLE_DELAY_MS);
        let timer = match window.request_idle_callback_with_options(handler, &options) {
            Ok(id) => BrowserTimer::Idle(id),
            Err(_) => {
                let id = window.set_timeout_with_callback_and_timeout_and_arguments_0(handler, 0).map_err(|_| "Could not schedule the effect histogram")?;
                BrowserTimer::Timeout(id)
            }
        };

        Ok(Self { window, timer, _callback: callback })
    }
}

impl Drop for HistogramSchedule {
    fn drop(&mut self) {
        match self.timer {
            BrowserTimer::Idle(id) => self.window.cancel_idle_callback(id),
            BrowserTimer::Timeout(id) => self.window.clear_timeout_with_handle(id),
        }
    }
}
