//! The view mode list opens tall enough for every mode, down to Other..., with no scrolling, as it did before the move
//! onto the shared components

use egui::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use texturecraft_ui_egui::TextureCraftApp;

const WINDOW_SIZE: egui::Vec2 = egui::vec2(1600.0, 960.0);

/// Frames for the first layout and fonts to settle, and for the list to open
const STARTUP_FRAMES: usize = 4;
const SETTLE_FRAMES: usize = 3;

#[test]
fn the_view_mode_list_shows_every_mode_at_once() {
    let session = texturecraft_engine::sample_session(256, 64).unwrap();
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|cc| TextureCraftApp::new(cc, session));
    // The labels below are English; a first run would speak the system's language
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(STARTUP_FRAMES);

    let picker = harness.query_all_by_role(Role::ComboBox).find(|node| node.accesskit_node().label().as_deref() == Some("View mode"));
    picker.unwrap_or_else(|| panic!("no view mode list")).click();
    harness.run_steps(SETTLE_FRAMES);

    // The open list's first mode and its last row "Other..." both stand inside the list's visible rect: a list that
    // scrolled would hold the last row past its own bottom
    let option = |label: &str| {
        harness
            .query_all_by_role(Role::ListBoxOption)
            .find(|node| node.accesskit_node().label().as_deref() == Some(label))
            .map(|node| node.rect())
            .unwrap_or_else(|| panic!("the open list has the option {label}"))
    };
    let (first, last) = (option("Material"), option("Other..."));
    let list = harness
        .query_all_by_role(Role::ListBox)
        .map(|node| node.rect())
        .filter(|rect| rect.contains(first.center()))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .unwrap_or_else(|| panic!("the open view mode list"));
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW_SIZE);
    assert!(window.contains_rect(list), "the open list stands inside the window: {list:?}");
    assert!(list.expand(1.0).contains_rect(last), "Other... is in view in the open list: {last:?} in {list:?}");
}
