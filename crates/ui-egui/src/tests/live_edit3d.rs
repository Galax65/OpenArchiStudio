//! An edit in the 3D view leaves the view live: while the scene of the edited model is made, the scene before it is drawn, turned
//! and picked, never an element the edit removed; on the card the edit is a patch over the mesh that is there, made whole once it
//! is big and editing pauses. After BIMCraft's tests of the same name.

use super::*;
use openarchistudio_core::model::Model;
use openarchistudio_core::view3d::Scene;
use openarchistudio_core::view3d::gpu::Mesh;

/// A point on the south wall's outer face (`BOX`'s walls are 200 mm thick about their lines).
const FACE: [f64; 3] = [5000.0, -100.0, 1500.0];

/// A drag with Shift and the middle button between points on screen, in steps: the view's turn.
fn turn(h: &mut Harness<BimApp>, a: Pos2, b: Pos2) {
    let mods = Modifiers::SHIFT;
    h.event(Event::ModifiersChanged(mods));
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::PointerButton { pos: a, button: PointerButton::Middle, pressed: true, modifiers: mods });
    h.run_steps(1);
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.event(Event::PointerMoved(a + (b - a) * t));
        h.run_steps(1);
    }
    h.event(Event::PointerButton { pos: b, button: PointerButton::Middle, pressed: false, modifiers: mods });
    h.run_steps(1);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(1);
}

/// The sample box's 3D view, open and made; with `columns` columns beside the box, so that an edit reaches few of the elements,
/// and on a card where one is given.
fn view3d(columns: i32, gpu: Option<crate::gpu::Gpu>) -> Harness<'static, BimApp> {
    let mut h = app(BOX);
    for k in 0..columns {
        h.state_mut().run("column", json!({"at": [12_000 + 900 * (k % 20), 600 + 900 * (k / 20)]}));
    }
    if let Some(gpu) = gpu {
        h.state_mut().card = crate::gpu::Card::with(gpu);
    }
    press(&mut h, "Default 3D View");
    assert_eq!(h.state().sheet, Sheet::View3D);
    assert!(h.state().orbit.scene.is_some(), "made");
    h
}

fn south(h: &Harness<BimApp>) -> Id {
    find(h, |e| matches!(e, Element::Wall(w) if w.start == P2(0.0, 0.0)))
}

/// The scene the view holds, and the model it is of.
fn held(h: &Harness<BimApp>) -> (Arc<Model>, Arc<Scene>) {
    let (m, s) = h.state().orbit.scene.as_ref().expect("a scene");
    (Arc::clone(m), Arc::clone(s))
}

/// The mesh the view draws from.
fn mesh_now(h: &Harness<BimApp>) -> Arc<Mesh> {
    match h.state().orbit.mesh.as_ref() {
        Some((_, Ok(mesh))) => Arc::clone(mesh),
        other => panic!("no mesh: {}", other.is_some()),
    }
}

/// The mesh an edit's patch is drawn over.
fn under(h: &Harness<BimApp>) -> Option<Arc<Mesh>> {
    mesh_now(h).under.as_ref().map(|u| Arc::clone(&u.mesh))
}

/// Editing paused long since.
fn pause(h: &mut Harness<BimApp>) {
    h.state_mut().orbit.patched_at = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60));
    h.run_steps(5);
}

fn of_the_model_now(h: &Harness<BimApp>) -> bool {
    Arc::ptr_eq(&held(h).0, &h.state().session.model)
}

/// That the scene held is the model's made whole, by its picture.
fn whole_now(h: &Harness<BimApp>) {
    let (model, scene) = held(h);
    assert!(scene.under.is_none());
    let whole = Scene::new(&model);
    let cam = whole.fit(openarchistudio_core::view3d::AZIMUTH, openarchistudio_core::view3d::ELEVATION, 160, 120);
    assert!(scene.render(&cam, &[]).rgba == whole.render(&cam, &[]).rgba, "the scene made whole");
}

#[test]
fn an_edit_keeps_the_scene_before_drawn_turned_and_picked_until_its_own_is_made() {
    let mut h = view3d(0, None);
    let (_, first) = held(&h);
    let south = south(&h);
    // An edit, its scene being made on the worker.
    h.state_mut().orbit.hold_build = true;
    h.state_mut().run("wall", json!({"points": [[0, 9000], [3000, 9000]]}));
    h.run_steps(2);
    assert_eq!(h.state().orbit.waiting, None, "no wait: the scene before is drawn");
    assert!(Arc::ptr_eq(&held(&h).1, &first), "the scene before is kept meanwhile");
    // Picked through the scene before, and turned.
    let at = h.state().screen3(FACE);
    click_at(&mut h, at);
    assert_eq!(h.state().selection, [south], "picked as the picture shows it");
    let before = h.state().orbit.camera.unwrap();
    let at = h.state().screen3(FACE);
    turn(&mut h, at, at + vec2(90.0, 0.0));
    let turned = h.state().orbit.camera.unwrap();
    assert!((turned.azimuth - before.azimuth).abs() > 10.0, "the view turns meanwhile: {turned:?} from {before:?}");
    // Made: the scene of the model now, drawn and picked.
    h.state_mut().orbit.hold_build = false;
    h.state_mut().orbit.requested = None;
    h.run();
    assert!(of_the_model_now(&h) && !Arc::ptr_eq(&held(&h).1, &first), "the scene of the model now");
    assert_eq!(h.state().orbit.waiting, None);
    assert_eq!(h.state().orbit.camera.map(|c| c.azimuth), Some(turned.azimuth), "the turn is kept");
}

#[test]
fn redo_after_undo_while_the_edit_is_still_being_built_requests_its_scene_again() {
    let mut h = view3d(0, None);
    let first = held(&h).0;
    h.state_mut().orbit.hold_build = true;
    h.state_mut().run("wall", json!({"points": [[0, 9000], [3000, 9000]]})).unwrap();
    h.run_steps(2);
    let edit = Arc::clone(&h.state().session.model);
    assert!(!of_the_model_now(&h));
    h.state_mut().run("undo", json!({})).unwrap();
    h.run_steps(2);
    assert!(Arc::ptr_eq(&first, &held(&h).0) && of_the_model_now(&h));
    h.state_mut().orbit.hold_build = false;
    h.state_mut().run("redo", json!({})).unwrap();
    h.run_steps(5);
    assert!(Arc::ptr_eq(&edit, &held(&h).0) && of_the_model_now(&h));
}

#[test]
fn an_element_an_edit_removed_is_neither_picked_nor_boxed_from_the_scene_before() {
    let mut h = view3d(0, None);
    let south = south(&h);
    h.state_mut().orbit.hold_build = true;
    h.state_mut().run("delete", json!({"ids": [south]}));
    h.run_steps(2);
    assert_eq!(h.state().orbit.waiting, None, "the scene before is drawn");
    let at = h.state().screen3(FACE);
    click_at(&mut h, at);
    assert!(!h.state().selection.contains(&south), "gone from the model, so not picked: {:?}", h.state().selection);
    // Boxed from right to left, which takes what it touches; the click may have begun a box where nothing is now.
    key(&mut h, Key::Escape);
    let rect = h.state().orbit.rect.shrink(60.0);
    let left = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.hover_at(rect.max);
    h.event(left(rect.max, true));
    h.run_steps(1);
    for t in [0.3, 0.6, 1.0] {
        h.hover_at(rect.max - rect.size() * t);
        h.run_steps(1);
    }
    h.event(left(rect.min, false));
    h.run_steps(2);
    assert!(h.state().selection.len() > 2, "the box selects: {:?}", h.state().selection);
    assert!(!h.state().selection.contains(&south), "nor boxed: {:?}", h.state().selection);
}

#[test]
fn another_project_waits_for_its_own_scene() {
    use crate::orbit::Waiting;
    let mut h = view3d(0, None);
    let mut other = openarchistudio_core::engine::Session::new();
    other.execute("wall", &json!({"points": [[0, 0], [8000, 0], [8000, 5000]]})).unwrap();
    let other = (*other.model).clone();
    h.state_mut().session.reset(other, None);
    h.run_steps(2);
    assert!(h.state().orbit.scene.is_none(), "this project's scene is let go");
    h.state_mut().orbit.hold_build = true;
    press(&mut h, "Default 3D View");
    h.run_steps(2);
    assert_eq!(h.state().orbit.waiting, Some(Waiting::Bare), "nothing of the project before is drawn");
}

#[test]
fn an_edit_on_the_card_is_a_patch_over_the_mesh_kept_until_editing_pauses() {
    let Some(gpu) = crate::gpu::headless() else {
        eprintln!("no graphics adapter here: the card's patch is not driven");
        return;
    };
    let mut h = view3d(60, Some(gpu));
    let south = south(&h);
    let first = mesh_now(&h);
    // The south wall moved out: drawn as a patch over the mesh the card holds.
    h.state_mut().run("move", json!({"ids": [south], "by": [0, -1500]}));
    h.run_steps(3);
    assert!(h.state().orbit.on_card, "{:?}", h.state().card.note);
    let patch = mesh_now(&h);
    assert!(under(&h).is_some_and(|m| Arc::ptr_eq(&m, &first)), "the mesh on the card is kept");
    assert!(patch.under.as_ref().unwrap().gone.contains(&south));
    assert!(of_the_model_now(&h), "it stands for the model now");
    // Picked where the patch draws it, and not where it was.
    let moved = h.state().screen3([5000.0, -1600.0, 1500.0]);
    click_at(&mut h, moved);
    assert_eq!(h.state().selection, [south], "picked where it is now");
    h.state_mut().selection.clear();
    // Near the top of the face it had: the default view looks down from the south, so lower the wall moved out stands in front.
    let was = h.state().screen3([5000.0, -100.0, 2900.0]);
    click_at(&mut h, was);
    assert!(!h.state().selection.contains(&south), "not where it was: {:?}", h.state().selection);
    key(&mut h, Key::Escape);
    h.state_mut().selection.clear();
    // Another edit: a patch again, over the same mesh; and undone, a patch with nothing of it, or none.
    h.state_mut().run("modify", json!({"id": south, "height": 4000}));
    h.run_steps(3);
    assert!(under(&h).is_some_and(|m| Arc::ptr_eq(&m, &first)), "still the mesh first made");
    assert!(!Arc::ptr_eq(&mesh_now(&h), &patch), "a patch of its own");
    // Editing pauses: the scene made whole, the patch let go, as a wall and its joins are a big share of a box.
    pause(&mut h);
    assert!(under(&h).is_none() && !Arc::ptr_eq(&mesh_now(&h), &first), "a mesh of the model now");
    assert!(of_the_model_now(&h));
    whole_now(&h);
    let moved = h.state().screen3([5000.0, -1600.0, 3500.0]);
    click_at(&mut h, moved);
    assert_eq!(h.state().selection, [south], "and picked there");
}

#[test]
fn a_small_patch_is_kept_however_long_editing_pauses_and_a_big_one_made_whole() {
    let Some(gpu) = crate::gpu::headless() else { return };
    let mut h = view3d(300, Some(gpu));
    let columns = ids(&h, "column");
    let first = mesh_now(&h);
    // One column moved: a patch, kept after a long pause, over the mesh first made.
    h.state_mut().run("move", json!({"ids": [columns[0]], "by": [0, 300]}));
    h.run_steps(3);
    assert_eq!(mesh_now(&h).small_patch(), Some(true));
    pause(&mut h);
    assert!(under(&h).is_some_and(|m| Arc::ptr_eq(&m, &first)), "a small patch is kept");
    // Undone, nothing is otherwise than in the mesh first made.
    h.state_mut().run("undo", json!({}));
    h.run_steps(3);
    assert!(Arc::ptr_eq(&mesh_now(&h), &first), "the mesh first made, alone again");
    assert!(of_the_model_now(&h));
    whole_now(&h);
    // A dozen: a big patch, made whole once editing pauses, and an edit while it is being made no patch lost.
    h.state_mut().run("move", json!({"ids": columns[1..13], "by": [0, 300]}));
    h.run_steps(3);
    assert_eq!(mesh_now(&h).small_patch(), Some(false));
    pause(&mut h);
    assert!(under(&h).is_none() && !Arc::ptr_eq(&mesh_now(&h), &first), "made whole");
    assert!(of_the_model_now(&h));
    whole_now(&h);
}

#[test]
fn a_patch_is_the_card_s_and_the_processor_draws_the_scene_made_whole() {
    let mut h = view3d(60, None);
    let south = south(&h);
    h.state_mut().run("move", json!({"ids": [south], "by": [0, -1500]}));
    h.run_steps(3);
    whole_now(&h);
    assert!(of_the_model_now(&h));
    // The card given up while it draws a patch: the processor draws the model now, whole.
    let Some(gpu) = crate::gpu::headless() else { return };
    let mut h = view3d(60, Some(gpu));
    h.state_mut().run("move", json!({"ids": [south], "by": [0, -1500]}));
    h.run_steps(3);
    assert!(under(&h).is_some());
    h.state_mut().card = Default::default();
    h.run_steps(4);
    assert!(!h.state().orbit.on_card && of_the_model_now(&h));
    whole_now(&h);
    let moved = h.state().screen3([5000.0, -1600.0, 1500.0]);
    click_at(&mut h, moved);
    assert_eq!(h.state().selection, [south]);
}

#[test]
fn a_section_box_s_caps_follow_an_edit_drawn_as_a_patch() {
    let Some(gpu) = crate::gpu::headless() else { return };
    let mut h = view3d(60, Some(gpu));
    let south = south(&h);
    h.state_mut().run("section_box", json!({"min": [-3000, -3000, -1000], "max": [40_000, 9000, 1500]}));
    h.run();
    let capped = |h: &Harness<BimApp>| {
        let caps = h.state().orbit.caps_shown().0.expect("caps");
        let model = &h.state().session.model;
        let look = openarchistudio_core::graphics::Look::of_3d(model);
        let whole = openarchistudio_core::view3d::CapSource::for_look_cancellable(model, &look, &|| false).unwrap();
        assert!(*caps == whole.caps_in(model, model.default_3d(), &look), "the caps of the model now");
    };
    capped(&h);
    for (cmd, p) in [
        ("move", json!({"ids": [south], "by": [0, -1500]})),
        ("modify", json!({"id": south, "height": 1300})),
        ("section_box", json!({"min": [-3000, -3000, -1000], "max": [40_000, 9000, 1200]})),
        ("undo", json!({})),
        ("undo", json!({})),
        ("undo", json!({})),
    ] {
        h.state_mut().run(cmd, p.clone());
        h.run();
        assert!(of_the_model_now(&h), "{cmd} {p}");
        capped(&h);
    }
    assert!(under(&h).is_none(), "all undone");
}
