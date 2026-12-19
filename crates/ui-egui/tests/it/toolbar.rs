//! The top bar and the status bar over the real app

use egui::accesskit::{Live, Role};
use egui::{Rect, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use texturecraft_engine::Session;
use texturecraft_ui_egui::TextureCraftApp;

/// Frames for the app to lay out its shell and fill the status bar
const SETTLE_FRAMES: usize = 4;

/// The rects of the painted text runs that read `text`
fn painted_text(harness: &Harness<'_, TextureCraftApp>, text: &str) -> Vec<Rect> {
    // A cached paint chunk (egui's `Shape::PaintChunk`) or a `Shape::Vec` holds its text inside it
    fn collect(shape: &egui::Shape, text: &str, found: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Text(run) if run.galley.text() == text => found.push(run.visual_bounding_rect()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, text, found)),
            egui::Shape::PaintChunk(shapes) => shapes.iter().for_each(|clipped| collect(&clipped.shape, text, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    harness.output().shapes.iter().for_each(|shape| collect(&shape.shape, text, &mut found));
    found
}

/// Guards #1332: each brush setting of the top bar is named, its name written over its slider as the bar showed it
/// before the move to craft-libs, so Flow, Stroke opacity and Spacing can be told apart
#[test]
fn brush_settings_are_named_over_their_sliders() {
    let session = texturecraft_engine::sample_session(256, 64).unwrap();
    let mut harness = Harness::builder()
        .with_size(vec2(1600.0, 1000.0))
        .with_pixels_per_point(1.0)
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|creation| TextureCraftApp::new(creation, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.state_mut().session.tool.tool = texturecraft_engine::Tool::Paint;
    harness.state_mut().session.tool.brush.flow = 0.0025;
    harness.run_steps(SETTLE_FRAMES + 2);

    // The bar's sliders lie above the views, whose top the 3D view reports
    let views_top = harness.state().viewport_rect.top();
    for name in ["Size", "Flow", "Stroke opacity", "Spacing"] {
        let slider = harness.query_all_by_role_and_label(Role::Slider, name).map(|node| node.rect()).find(|rect| rect.bottom() <= views_top);
        let slider = slider.unwrap_or_else(|| panic!("the top bar shows the {name} slider"));
        let over = painted_text(&harness, name)
            .into_iter()
            .any(|text| text.bottom() <= slider.top() + 1.0 && text.left() < slider.right() && text.right() > slider.left());
        assert!(over, "{name} is written over its slider {slider:?}");
        if name == "Flow" {
            assert!(
                painted_text(&harness, "0.25").iter().any(|text| text.bottom() <= slider.top() + 1.0 && text.x_range().intersects(slider.x_range())),
                "a quarter percent flow must not read as zero"
            );
            let value = painted_text(&harness, "0.25")
                .into_iter()
                .find(|text| text.bottom() <= slider.top() + 1.0 && text.x_range().intersects(slider.x_range()))
                .expect("the Flow value");
            assert!(value.center().x > slider.center().x, "the value belongs at the end of the track: {value:?} over {slider:?}");
        }
    }
    harness.state_mut().session.tool.tool = texturecraft_engine::Tool::PolygonFill;
    harness.run_steps(SETTLE_FRAMES);
    assert_eq!(harness.state().viewport_rect.top(), views_top, "changing to a tool without sliders moved the view");
}

/// Guards that the status bar names the compositor mode with the reason app logic gives (the CPU fallback without a
/// GPU, `gpu.rs` `compositor_status`) and announces it through the bar's polite live region
#[test]
fn compositor_status_announces_the_cpu_fallback_and_its_reason() {
    let session = Session::new_project("Compositor status", texturecraft_engine::geom::primitives::cube(1.0), "builtin:cube", None, 128).unwrap();
    let mut harness = Harness::builder()
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|creation| TextureCraftApp::new(creation, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(SETTLE_FRAMES);

    let status = harness.get_by_label("Layers: CPU");
    let reason = status.accesskit_node().description();
    assert!(reason.is_some_and(|reason| !reason.is_empty()), "the compositor label carries its reason");

    let label = status.rect();
    let announced = harness.query_all_by_role(Role::Status).any(|region| region.accesskit_node().live() == Live::Polite && region.rect().contains_rect(label));
    assert!(announced, "the compositor label sits in the status bar's polite live region");
}
