//! The eframe web runner: canvas lookup, backend selection, the loading screen's startup steps,
//! browser shortcuts the app takes over, the unsaved-changes guard on close, and startup errors
//! shown in the page.

use texturecraft_engine::Session;
use texturecraft_ui_egui::TextureCraftApp;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

const CANVAS_ID: &str = "texturecraft_canvas";
const LOADING_ID: &str = "texturecraft_loading";
const STATUS_ID: &str = "texturecraft_status";
const PROGRESS_ID: &str = "texturecraft_progress";

// This binary also runs as a module inside a longer-lived page.
thread_local! {
   static RUNNER: std::cell::RefCell<Option<eframe::WebRunner>> = const { std::cell::RefCell::new(None) };
}
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn destroy() {
    if let Some(runner) = RUNNER.with(|slot| slot.take()) {
        runner.destroy();
    }
    CTX.with(|slot| slot.take());
}
fn page_host() -> bool {
    web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(CANVAS_ID)).and_then(|e| e.get_attribute("data-host")).as_deref()
        == Some("page")
}

pub fn start() {
    if page_host() {
        return;
    }
    capture_app_shortcuts();
    guard_unsaved_changes();
    wasm_bindgen_futures::spawn_local(async {
        let _ = mount().await;
    });
}
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn mount() -> Result<(), wasm_bindgen::JsValue> {
    destroy();

    eframe::WebLogger::init(log::LevelFilter::Info).ok();

    let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let canvas = document.get_element_by_id(CANVAS_ID).and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok()).ok_or("missing canvas")?;
    let runner = eframe::WebRunner::new();
    RUNNER.with(|slot| slot.replace(Some(runner.clone())));
    let result = run(canvas, &runner).await.map_err(wasm_bindgen::JsValue::from);
    if let Some(el) = document.get_element_by_id(LOADING_ID) {
        match &result {
            Ok(()) => el.remove(),
            Err(e) => {
                log::error!("TextureCraft failed to start: {e:?}");
                el.set_text_content(Some(&format!(
                    "TextureCraft failed to start: {e:?}. It needs a browser with WebGPU (current Chrome, Edge or Safari) or at least WebGL2."
                )));
            }
        }
    }
    if result.is_err() {
        destroy();
    }
    result
}

async fn run(canvas: web_sys::HtmlCanvasElement, runner: &eframe::WebRunner) -> Result<(), String> {
    // The WebAssembly has downloaded and compiled when this runs
    step(0.5, "Preparing the app…").await;

    let icon_font = bundle_asset("Phosphor.ttf", include_bytes!("../../../vendor/egui-phosphor/res/Phosphor.ttf").len()).await?;
    let studio = bundle_asset("studio_small_09_512.hdr", include_bytes!("../../../assets/hdr/studio_small_09_512.hdr").len())
        .await
        .inspect_err(|error| log::warn!("{error}. Using procedural studio lighting"))
        .ok();
    texturecraft_ui_egui::web_assets::install(icon_font, studio);

    // The app starts with no project, like File > Close
    let session = Session::closed().map_err(|e| e.to_string())?;
    step(0.8, "Starting the renderer…").await;
    let mut options = eframe::WebOptions::default();
    if query().contains("webgl")
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup
    {
        create.instance_descriptor.backends = eframe::wgpu::Backends::GL;
    }

    runner
        .start(
            canvas,
            options,
            Box::new(|cc| {
                CTX.with(|slot| slot.replace(Some(cc.egui_ctx.clone())));
                texturecraft_ui_egui::framework::install_headless(&cc.egui_ctx);
                let mut app = TextureCraftApp::new(cc, session);
                if let Some(rs) = &cc.wgpu_render_state {
                    let backend = rs.adapter.get_info().backend;
                    log::info!("TextureCraft: wgpu backend {backend:?}");
                    if backend == eframe::wgpu::Backend::Gl {
                        app.banner = Some(texturecraft_ui_egui::WEBGL_NOTICE);
                    }
                }
                Ok(Box::new(app))
            }),
        )
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{e:?}")))
}

/// Reads an asset preloaded alongside the Wasm from the packaged site's own URL prefix.
async fn bundle_asset(name: &str, expected_bytes: usize) -> Result<Vec<u8>, String> {
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window().ok_or_else(|| "no browser window".to_owned())?;
    let error = |value: wasm_bindgen::JsValue| format!("loading {name} failed: {value:?}");
    let response = JsFuture::from(window.fetch_with_str(&format!(
        "{}{name}",
        window.document().and_then(|doc| doc.get_element_by_id(CANVAS_ID)).and_then(|c| c.get_attribute("data-asset-base")).unwrap_or_default()
    )))
    .await
    .map_err(error)?
    .dyn_into::<web_sys::Response>()
    .map_err(error)?;
    if !response.ok() {
        return Err(format!("loading {name} returned HTTP {}", response.status()));
    }

    let buffer = JsFuture::from(response.array_buffer().map_err(error)?).await.map_err(error)?;
    let bytes = js_sys::Uint8Array::new(&buffer);
    if bytes.length() as usize != expected_bytes {
        return Err(format!("packaged {name} has {} bytes, expected {expected_bytes}", bytes.length()));
    }

    Ok(bytes.to_vec())
}

/// Show a startup step on the loading screen and let the browser paint it before the next
/// (blocking) step runs.
async fn step(progress: f32, status: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(el) = document.get_element_by_id(STATUS_ID) {
        el.set_text_content(Some(status));
    }
    if let Some(el) = document.get_element_by_id(PROGRESS_ID) {
        let _ = el.set_attribute("value", &progress.to_string());
    }
    // A timer longer than a frame lets the browser paint the step before work resumes. Not
    // `requestAnimationFrame`: it never fires in a background tab, which would stall startup.
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 20);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The app's shortcuts (Ctrl+S, Ctrl+O, Ctrl+D, F5…) would also trigger the browser's own
/// actions; take them first. Copy, cut and paste stay with the browser, which turns them into
/// the clipboard events egui reads. Shortcuts the browser reserves (Ctrl+N, Ctrl+T, Ctrl+W)
/// never reach the page.
fn capture_app_shortcuts() {
    let Some(window) = web_sys::window() else { return };
    let on_key = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|e: web_sys::KeyboardEvent| {
        let key = eframe::egui::Key::from_name(&e.key()).or_else(|| eframe::egui::Key::from_name(&e.code()));
        let Some(key) = key else { return };
        let mods = eframe::egui::Modifiers {
            alt: e.alt_key(),
            ctrl: e.ctrl_key(),
            shift: e.shift_key(),
            mac_cmd: e.meta_key(),
            command: e.ctrl_key() || e.meta_key(),
        };
        if texturecraft_ui_egui::keymap::captured(mods, key) {
            e.prevent_default();
        }
    });
    let options = web_sys::AddEventListenerOptions::new();
    options.set_capture(true);
    if let Err(e) = window.add_event_listener_with_callback_and_add_event_listener_options("keydown", on_key.as_ref().unchecked_ref(), &options) {
        log::warn!("couldn't take over the browser's shortcuts: {e:?}");
    }
    // The listener lives as long as the page.
    on_key.forget();
}

/// Closing or reloading the tab with unsaved changes makes the browser ask first (it shows its
/// own message; pages can't word it).
fn guard_unsaved_changes() {
    let Some(window) = web_sys::window() else { return };
    let on_unload = Closure::<dyn FnMut(web_sys::BeforeUnloadEvent)>::new(|e: web_sys::BeforeUnloadEvent| {
        if texturecraft_ui_egui::web_files::unsaved() {
            e.prevent_default();
            // Browsers that predate `preventDefault` here read the return value.
            e.set_return_value("unsaved");
        }
    });
    if let Err(e) = window.add_event_listener_with_callback("beforeunload", on_unload.as_ref().unchecked_ref()) {
        log::warn!("couldn't guard unsaved changes on close: {e:?}");
    }
    on_unload.forget();
}

fn query() -> String {
    if page_host() {
        return String::new();
    }
    web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default()
}

thread_local! {
   static CTX:std::cell::RefCell<Option<eframe::egui::Context>> = const { std::cell::RefCell::new(None) };
}
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn request(method: &str, params: wasm_bindgen::JsValue) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    let ctx = CTX.with(|slot| slot.borrow().clone()).ok_or("not running")?;
    let runner = RUNNER.with(|slot| slot.borrow().clone()).ok_or("not running")?;
    let mut app = runner.app_mut::<TextureCraftApp>().ok_or("no app")?;
    let (method, input) = match method {
        "document.inspect" => ("session.inspect", serde_json::json!({})),
        "engine.commands" => ("command.list", serde_json::json!({})),
        "engine.execute" => {
            let id = js_sys::Reflect::get(&params, &"command".into())?.as_string().ok_or("no command")?;
            if !matches!(id.as_str(), "edit.undo" | "edit.redo") {
                return Err("unsupported command".into());
            }
            ("command.run", serde_json::json!({"id":id,"params":{}}))
        }
        _ => return Err("unsupported request".into()),
    };
    let reply = texturecraft_ui_egui::control::handle(&mut app, &ctx, method, &input);
    if reply["ok"] != true {
        return Err("command rejected".into());
    }
    ctx.request_repaint();
    js_sys::JSON::parse(&reply["result"].to_string())
}

/// Hand changes to the native input pass without borrowing an active frame.
#[wasm_bindgen::prelude::wasm_bindgen(js_name = setAppearance)]
pub fn set_appearance(percent: u16, dark: bool) {
    if !(100..=125).contains(&percent) {
        return;
    }
    CTX.with_borrow(|slot| {
        if let Some(ctx) = slot {
            ctx.data_mut(|data| data.insert_temp(eframe::egui::Id::unique("page-appearance"), (percent, dark)));
            ctx.request_repaint();
        }
    });
}
