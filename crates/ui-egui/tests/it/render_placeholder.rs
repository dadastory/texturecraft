//! Rendering mode's 3D view before its first image: it says the render is starting, until the image replaces it

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use texturecraft_ui_egui::TextureCraftApp;
use texturecraft_ui_egui::state::Mode;

use crate::{BAKE_RESOLUTION, STARTUP_FRAMES, STEP_UNTIL_FRAMES, STEP_UNTIL_PAUSE, TEXTURE_RESOLUTION};

const STARTING: &str = "Starting render...";

/// Whether the last frame painted `text`
fn painted(harness: &Harness<'_, TextureCraftApp>, text: &str) -> bool {
    harness.output().shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(found) if found.galley.text() == text))
}

#[test]
fn the_render_view_says_it_is_starting_until_its_first_image() {
    let session = texturecraft_engine::sample_session(TEXTURE_RESOLUTION, BAKE_RESOLUTION).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1600.0, 960.0))
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|cc| TextureCraftApp::new(cc, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(STARTUP_FRAMES);
    assert!(!painted(&harness, STARTING), "painting mode shows the scene, not the render's placeholder");

    harness.state_mut().ui.mode = Mode::Rendering;
    harness.run_steps(1);
    assert!(painted(&harness, STARTING), "the render has no image on its first frame");

    // The headless app renders on the CPU; its first samples replace the placeholder
    let mut frames = 0;
    while painted(&harness, STARTING) {
        assert!(frames < STEP_UNTIL_FRAMES, "the render never showed its first image");
        std::thread::sleep(STEP_UNTIL_PAUSE);
        harness.run_steps(1);
        frames += 1;
    }
}

#[test]
fn the_rendering_card_puts_samples_and_bounces_side_by_side() {
    let session = texturecraft_engine::sample_session(TEXTURE_RESOLUTION, BAKE_RESOLUTION).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1600.0, 960.0))
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|cc| TextureCraftApp::new(cc, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(STARTUP_FRAMES);
    harness.state_mut().ui.mode = Mode::Rendering;
    harness.run_steps(STARTUP_FRAMES);

    let samples: Vec<egui::Rect> = harness.query_all_by_label("Samples").map(|node| node.rect()).collect();
    let bounces: Vec<egui::Rect> = harness.query_all_by_label("Bounces").map(|node| node.rect()).collect();
    assert!(
        samples.iter().any(|samples| bounces.iter().any(|bounces| samples.max.x <= bounces.min.x && samples.y_range().intersects(bounces.y_range()))),
        "Bounces stands beside Samples on one line, clear of it: {samples:?} {bounces:?}"
    );
}

/// Guards #1345: the Rendering card is a compact card over the render, as before the move to craft-libs: it takes a
/// small part of the 3D view's width, and "Save render..." and "Back to painting" stand side by side
#[test]
fn the_rendering_card_is_compact_with_its_buttons_side_by_side() {
    let session = texturecraft_engine::sample_session(TEXTURE_RESOLUTION, BAKE_RESOLUTION).unwrap();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1600.0, 960.0))
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|cc| TextureCraftApp::new(cc, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(STARTUP_FRAMES);
    harness.state_mut().ui.mode = Mode::Rendering;
    harness.run_steps(STARTUP_FRAMES);

    let view = harness.state().viewport_rect;
    let save = harness.query_by_label("Save render...").map(|node| node.rect()).expect("the card shows Save render...");
    let back = harness.query_by_label("Back to painting").map(|node| node.rect()).expect("the card shows Back to painting");
    assert!(save.max.x <= back.min.x && save.y_range().intersects(back.y_range()), "the buttons stand side by side: {save:?} {back:?}");
    let samples = harness.query_all_by_label("Samples").map(|node| node.rect()).fold(save, |all, rect| all.union(rect));
    // Bounces is in the second column. The buttons alone stay close even when the card fills the view.
    let bounces = harness.query_all_by_label("Bounces").map(|node| node.rect()).reduce(|a, b| a.union(b)).expect("the card shows Bounces");
    let card = samples.union(back).union(bounces);
    let progress =
        harness.query_all_by_role(egui::Role::ProgressIndicator).map(|node| node.rect()).find(|rect| rect.intersects(view)).expect("render progress");
    assert!(progress.right() >= back.center().x, "progress spans both columns: {progress:?} over {card:?}");
    assert!(card.width() < view.width() / 2.0, "the card takes a small part of the view's width: {card:?} in {view:?}");
}
