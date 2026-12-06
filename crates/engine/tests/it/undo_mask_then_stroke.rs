//! Paint routing when history restores or removes a layer mask (issue #307).

use serde_json::{Value, json};
use texturecraft_engine::core::LayerId;
use texturecraft_engine::geom::glam::Vec2;
use texturecraft_engine::geom::primitives;
use texturecraft_engine::{Session, StackTarget, execute};

fn paint_session() -> Session {
    let mut session = Session::new_project("t", primitives::sphere(1.0, 48, 24), "builtin:random", None, 256).unwrap();
    session.viewport = Vec2::new(400.0, 400.0);
    execute(&mut session, "layer.add.fill", &json!({"color": [0.2, 0.5, 0.3], "roughness": 0.7})).unwrap();
    run(&mut session, "layer.add.paint");

    execute(&mut session, "tool.brush", &json!({"size": 20, "hardness": 50, "opacity": 0.8})).unwrap();
    execute(&mut session, "tool.paint", &Value::Null).unwrap();
    execute(&mut session, "tool.material", &json!({"channel": "baseColor", "color": [0.9, 0.3, 0.9]})).unwrap();

    session
}

fn stroke(session: &mut Session, start_px: [i32; 2], end_px: [i32; 2]) {
    execute(session, "tool.stroke", &json!({"points": [start_px, end_px]})).unwrap();
    session.update();
}

fn run(session: &mut Session, command: &str) -> Value {
    let result = execute(session, command, &Value::Null).unwrap();
    session.update();

    result
}

fn has_own_mask(session: &Session) -> bool {
    let layer_id = session.selected_layer().unwrap();
    session.project().layer(layer_id).unwrap().mask.is_some()
}

fn assert_stroke_label(session: &Session, prefix: &str) {
    let layer = session.project().layer(session.selected_layer().unwrap()).unwrap();
    assert_eq!(session.undo_label(), Some(format!("{prefix} {}", layer.name).as_str()));
}

fn assert_mask_has_paint(session: &Session) {
    let layer_id = session.selected_layer().unwrap();
    let owner = session.project().mask_owner(layer_id);
    let mask = session.project().layer(owner).unwrap().mask.as_ref().unwrap();
    let [paint] = mask.effects.as_slice() else {
        panic!("expected one mask effect from the stroke");
    };

    assert!(session.doc.pixels.masks.get(&paint.id).is_some_and(|image| image.allocated_count() > 0));
}

#[test]
fn the_first_mask_dab_undoes_and_redoes_locally_through_a_blur() {
    let mut session = Session::new_project("Mask history", primitives::plane(1.0, 1), "builtin:plane", None, 512).unwrap();
    let layer = execute(&mut session, "layer.add.fill", &json!({"color": [1.0, 0.25, 0.0]})).unwrap()["layer"].clone();
    execute(&mut session, "mask.add.black", &Value::Null).unwrap();
    let paint = execute(&mut session, "effect.add.paint", &json!({"target": "mask"})).unwrap()["effect"].clone();
    execute(&mut session, "effect.add.filter", &json!({"target": "mask", "filter": "blur", "radius": 8})).unwrap();
    execute(&mut session, "layer.select", &json!({"layer": layer, "target": paint})).unwrap();
    execute(&mut session, "tool.brush", &json!({"size": 0.03, "hardness": 100})).unwrap();
    session.update();
    let before = session.caches[0].composite.clone();
    session.begin_stroke_uv(Vec2::splat(0.499), 1.0).unwrap();
    session.end_stroke().unwrap();
    session.update();
    let painted = session.caches[0].composite.clone();
    assert_ne!(painted, before);

    for (command, expected) in [("edit.undo", &before), ("edit.redo", &painted)] {
        execute(&mut session, command, &Value::Null).unwrap();
        let cache = &session.caches[0];
        assert!(!cache.dirty.is_empty() && cache.dirty.len() < cache.covered_tiles.len());
        session.update();
        assert_eq!(&session.caches[0].composite, expected);
        session.caches[0].invalidate_all();
        session.update();
        assert_eq!(&session.caches[0].composite, expected);
    }
}

#[test]
fn redoing_add_mask_paints_into_the_mask_again() {
    let mut session = paint_session();
    stroke(&mut session, [130, 130], [170, 150]);
    run(&mut session, "mask.add.white");
    run(&mut session, "edit.undo");

    run(&mut session, "edit.redo");

    assert!(has_own_mask(&session));
    assert_eq!(session.target, StackTarget::Mask);

    stroke(&mut session, [167, 183], [207, 203]);

    assert_stroke_label(&session, "Paint mask of");
    assert_mask_has_paint(&session);
}

#[test]
fn undoing_a_paint_effect_then_stroking_paints_the_layer() {
    let mut session = paint_session();
    run(&mut session, "mask.add.white");
    execute(&mut session, "effect.add.paint", &json!({"target": "mask"})).unwrap();
    session.update();

    run(&mut session, "edit.undo");
    run(&mut session, "edit.undo");

    assert_eq!(session.target, StackTarget::Content);

    stroke(&mut session, [130, 130], [170, 150]);

    assert_stroke_label(&session, "Paint on");
    assert!(!has_own_mask(&session));
}

#[test]
fn two_strokes_without_a_mask_are_both_paint_strokes() {
    let mut session = paint_session();
    let previous_history_size = session.iter_history_labels().len();

    stroke(&mut session, [130, 130], [170, 150]);
    assert_stroke_label(&session, "Paint on");

    stroke(&mut session, [167, 183], [207, 203]);
    assert_stroke_label(&session, "Paint on");
    assert_eq!(session.iter_history_labels().len(), previous_history_size + 2);
}

#[test]
fn undoing_a_mask_delete_returns_to_the_mask() {
    let mut session = paint_session();
    stroke(&mut session, [130, 130], [170, 150]);
    run(&mut session, "mask.add.white");
    run(&mut session, "mask.remove");

    assert!(!has_own_mask(&session));
    assert_eq!(session.target, StackTarget::Content);

    run(&mut session, "edit.undo");

    assert!(has_own_mask(&session));
    assert_eq!(session.target, StackTarget::Mask);

    stroke(&mut session, [167, 183], [207, 203]);

    assert_stroke_label(&session, "Paint mask of");
    assert_mask_has_paint(&session);
}

#[test]
fn redoing_a_mask_delete_returns_to_the_content() {
    let mut session = paint_session();
    run(&mut session, "mask.add.white");
    run(&mut session, "mask.remove");
    run(&mut session, "edit.undo");
    assert_eq!(session.target, StackTarget::Mask);

    run(&mut session, "edit.redo");

    assert!(!has_own_mask(&session));
    assert_eq!(session.target, StackTarget::Content);

    stroke(&mut session, [130, 130], [170, 150]);

    assert_stroke_label(&session, "Paint on");
    assert!(!has_own_mask(&session));
}

#[test]
fn undoing_inherited_mask_removal_paints_into_the_source_mask() {
    let mut session = paint_session();
    let source = session.selected_layer().unwrap();
    run(&mut session, "mask.add.white");
    run(&mut session, "layer.instance");
    run(&mut session, "mask.remove");

    run(&mut session, "edit.undo");

    assert!(!has_own_mask(&session));
    assert_eq!(session.project().mask_owner(session.selected_layer().unwrap()), source);
    assert_eq!(session.target, StackTarget::Mask);

    stroke(&mut session, [167, 183], [207, 203]);

    assert_mask_has_paint(&session);
}

fn instance_after_removing_override() -> (Session, LayerId, LayerId) {
    let mut session = paint_session();
    let source = session.selected_layer().unwrap();
    run(&mut session, "mask.add.white");
    let instance = LayerId(run(&mut session, "layer.instance")["layer"].as_u64().unwrap());
    assert_eq!(session.selected_layer(), Some(instance));

    run(&mut session, "mask.add.white");
    run(&mut session, "mask.remove");

    assert!(!has_own_mask(&session));
    assert_eq!(session.project().mask_owner(instance), source);
    assert_eq!(session.target, StackTarget::Content);

    (session, source, instance)
}

#[test]
fn undoing_instance_override_removal_paints_into_the_override() {
    let (mut session, _, _) = instance_after_removing_override();

    run(&mut session, "edit.undo");

    assert!(has_own_mask(&session));
    assert_eq!(session.target, StackTarget::Mask);

    stroke(&mut session, [167, 183], [207, 203]);

    assert_mask_has_paint(&session);
}

#[test]
fn redoing_instance_override_removal_keeps_paint_out_of_the_source_mask() {
    let (mut session, source, instance) = instance_after_removing_override();
    run(&mut session, "edit.undo");
    assert_eq!(session.target, StackTarget::Mask);

    run(&mut session, "edit.redo");

    assert!(!has_own_mask(&session));
    assert_eq!(session.project().mask_owner(instance), source);
    assert_eq!(session.target, StackTarget::Content);

    stroke(&mut session, [130, 130], [170, 150]);

    assert_stroke_label(&session, "Paint on");
    assert!(session.doc.pixels.layers.iter().any(|((owner, _), image)| *owner == source && image.allocated_count() > 0));
    assert!(session.project().layer(source).unwrap().mask.as_ref().unwrap().effects.is_empty());
}

fn assert_creation_redo_keeps_content(command: &str) {
    let mut session = paint_session();
    run(&mut session, "mask.add.white");
    execute(&mut session, "layer.select", &json!({"target": "content"})).unwrap();
    let created = LayerId(run(&mut session, command)["layer"].as_u64().unwrap());
    assert_eq!(session.selected_layer(), Some(created));
    assert_eq!(session.target, StackTarget::Content, "{command}");

    run(&mut session, "edit.undo");
    run(&mut session, "edit.redo");

    assert_eq!(session.selected_layer(), Some(created));
    let owner = session.project().mask_owner(created);
    assert!(session.project().layer(owner).unwrap().mask.is_some(), "{command}");
    assert_eq!(session.target, StackTarget::Content, "{command}");

    stroke(&mut session, [130, 130], [170, 150]);

    assert_stroke_label(&session, "Paint on");
}

#[test]
fn redoing_instance_creation_keeps_content_selected() {
    assert_creation_redo_keeps_content("layer.instance");
}

#[test]
fn redoing_masked_layer_duplication_keeps_content_selected() {
    assert_creation_redo_keeps_content("layer.duplicate");
}
