//! Tooltips of shared controls show as they did before the move onto craft-libs (#1326): the info icons of Mesh
//! Export Options explain their option, and the eye of a layer row tells its Alt clicks

use egui::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use texturecraft_ui_egui::TextureCraftApp;

const WINDOW_SIZE: egui::Vec2 = egui::vec2(1600.0, 960.0);

/// Frames for the first layout and fonts to settle, and for a click or a key to land
const STARTUP_FRAMES: usize = 4;
const SETTLE_FRAMES: usize = 3;

/// Frames past the tooltip delay under a resting pointer
const TOOLTIP_FRAMES: usize = 60;

fn app() -> Harness<'static, TextureCraftApp> {
    let session = texturecraft_engine::sample_session(256, 64).unwrap();
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .with_context_setup(texturecraft_ui_egui::framework::install_headless)
        .build_eframe(|cc| TextureCraftApp::new(cc, session));
    harness.state_mut().ui.prefs.language = "en".into();
    harness.run_steps(STARTUP_FRAMES);
    harness
}

/// Whether some painted text of the last frame contains `text`
fn paints(harness: &Harness<'_, TextureCraftApp>, text: &str) -> bool {
    fn find(shape: &egui::Shape, text: &str) -> bool {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().any(|shape| find(shape, text)),
            egui::Shape::Text(shape) => shape.galley.text().contains(text),
            _ => false,
        }
    }
    harness.output().shapes.iter().any(|clipped| find(&clipped.shape, text))
}

/// Rests the pointer on `at` past the tooltip delay
fn rest_at(harness: &mut Harness<'_, TextureCraftApp>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run_steps(TOOLTIP_FRAMES);
}

#[test]
fn each_mesh_export_info_icon_explains_its_option() {
    let mut harness = app();
    let ctx = harness.ctx.clone();
    texturecraft_ui_egui::menus::invoke(harness.state_mut(), &ctx, "file.exportMesh");
    harness.run_steps(SETTLE_FRAMES);
    assert!(harness.query_all_by_role_and_label(Role::Dialog, "Mesh Export Options").next().is_some(), "the options are open");
    for (icon, explanation) in [("About Apply triangulation", "always triangulated"), ("About Recompute vertex normals", "newly computed ones")] {
        assert!(!paints(&harness, explanation), "{icon}: no explanation before the pointer rests on it");
        let at = harness.get_all_by_label(icon).next().unwrap_or_else(|| panic!("{icon}")).rect().center();
        rest_at(&mut harness, at);
        assert!(paints(&harness, explanation), "{icon}: the explanation shows on hover");
    }
}

#[test]
fn a_layer_eye_tells_its_alt_clicks() {
    let mut harness = app();
    let eye = harness
        .query_all_by_label_contains("Layer 2")
        .filter(|node| node.accesskit_node().toggled().is_some())
        .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .map(|node| node.rect().center())
        .expect("the eye of Layer 2");
    assert!(!paints(&harness, "Alt+Shift+click"), "no hint before the pointer rests on the eye");
    rest_at(&mut harness, eye);
    assert!(paints(&harness, "Alt+Shift+click"), "the eye's tooltip tells Alt+click and Alt+Shift+click");
}
