//! The Morph tool in a plan and on a face of the 3D view, a morph's Properties and plan display, and Modify Morph.
use super::*;
use crate::morph::{Method, Modify};

/// The morph that `clicks` of `method` make, which is selected once made.
fn drawn(h: &mut Harness<BimApp>, method: Method, clicks: &[P2]) -> Id {
    let before = ids(h, "morph");
    tool(h, "Morph");
    h.state_mut().morph.method = method;
    h.run();
    for p in clicks {
        click(h, *p);
    }
    made(h, &before)
}

fn made(h: &Harness<BimApp>, before: &[Id]) -> Id {
    let made: Vec<Id> = ids(h, "morph").into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(made.len(), 1, "{}", h.state().status.text);
    assert_eq!((h.state().selection.clone(), h.state().tool.clone()), (made.clone(), Tool::Modify), "finished, it is selected");
    made[0]
}

fn number(h: &Harness<BimApp>, id: Id, key: &str) -> f64 {
    field(h, id, key).as_f64().unwrap_or(f64::NAN)
}

const CORNERS: [P2; 4] = [P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 3000.0), P2(0.0, 3000.0)];

#[test]
fn each_method_takes_its_clicks_and_makes_a_morph_in_one_step() {
    let mut h = app("");
    let slab = drawn(&mut h, Method::Polygon, &[CORNERS[0], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[0]]);
    assert_eq!((number(&h, slab, "volume_m3"), number(&h, slab, "faces")), (12.0, 6.0), "a metre high, as the Options Bar says");
    h.state_mut().run("undo", json!({}));
    assert!(ids(&h, "morph").is_empty(), "one step");
    let mut h = app("");
    let block = drawn(&mut h, Method::Rectangle, &[CORNERS[0], CORNERS[2]]);
    assert_eq!(number(&h, block, "volume_m3"), 12.0);
    let mut h = app("");
    // Its side at a slope, and 5 m across it.
    let turned = drawn(&mut h, Method::Rotated, &[P2(0.0, 0.0), P2(3000.0, 4000.0), P2(-4000.0, 3000.0)]);
    assert!((number(&h, turned, "volume_m3") - 25.0).abs() < 0.01, "{}", number(&h, turned, "volume_m3"));
}

#[test]
fn enter_ends_an_outline_and_no_height_makes_a_flat_face() {
    let mut h = app("");
    tool(&mut h, "Morph");
    type_into(&mut h, "Height:", "0");
    for p in &CORNERS[..3] {
        click(&mut h, *p);
    }
    key(&mut h, Key::Enter);
    let id = made(&h, &[]);
    assert_eq!((number(&h, id, "faces"), field(&h, id, "solid")), (1.0, json!(false)));
    assert_eq!(number(&h, id, "plan_area_m2"), 6.0);
}

#[test]
fn a_revolved_morph_takes_its_outline_then_the_line_it_turns_about() {
    let mut h = app("");
    tool(&mut h, "Morph");
    h.state_mut().morph.method = Method::Revolved;
    h.run();
    // A square ring, 1 m to 2 m from the line.
    for p in [P2(1000.0, 0.0), P2(2000.0, 0.0), P2(2000.0, 1000.0), P2(1000.0, 1000.0), P2(1000.0, 0.0)] {
        click(&mut h, p);
    }
    assert!(ids(&h, "morph").is_empty() && h.state().morph.profile().is_some_and(|(p, closed)| p.len() == 4 && *closed));
    click(&mut h, P2(0.0, 0.0));
    click(&mut h, P2(0.0, 3000.0));
    let id = made(&h, &[]);
    let volume = number(&h, id, "volume_m3");
    assert!((volume - std::f64::consts::PI * 3.0).abs() < 0.2, "{volume}");
}

#[test]
fn escape_drops_the_clicks_then_the_tool() {
    let mut h = app("");
    tool(&mut h, "Morph");
    h.state_mut().morph.method = Method::Revolved;
    h.run();
    click(&mut h, P2(1000.0, 0.0));
    click(&mut h, P2(2000.0, 0.0));
    key(&mut h, Key::Enter);
    assert!(h.state().morph.profile().is_some());
    key(&mut h, Key::Escape);
    assert!(h.state().morph.profile().is_none());
    assert_eq!(h.state().tool, Tool::Morph(Vec::new()));
    key(&mut h, Key::Escape);
    assert_eq!(h.state().tool, Tool::Modify);
}

#[test]
fn a_wrong_height_is_said_and_makes_nothing() {
    let mut h = app("");
    tool(&mut h, "Morph");
    h.state_mut().morph.method = Method::Rectangle;
    h.run();
    type_into(&mut h, "Height:", "tall");
    click(&mut h, CORNERS[0]);
    click(&mut h, CORNERS[2]);
    assert!(ids(&h, "morph").is_empty() && h.state().status.error, "{}", h.state().status.text);
}

#[test]
fn in_the_3d_view_it_stands_on_the_face_it_is_drawn_on() {
    let mut h = app(r#"floor {"boundary": [[0,0],[9000,0],[9000,9000],[0,9000]], "offset": 500}"#);
    press(&mut h, "Default 3D View");
    h.state_mut().set_tool(Tool::Morph(Vec::new()));
    h.state_mut().morph.method = Method::Rectangle;
    for p in [[2000.0, 2000.0, 500.0], [5000.0, 4000.0, 500.0]] {
        let at = h.state().screen3(p);
        click_at(&mut h, at);
    }
    let id = made(&h, &[]);
    assert_eq!((number(&h, id, "bottom"), number(&h, id, "top")), (500.0, 1500.0), "on the floor's top");
}

#[test]
fn its_properties_change_it() {
    let mut h = app("");
    let id = drawn(&mut h, Method::Rectangle, &[CORNERS[0], CORNERS[2]]);
    type_into(&mut h, "Height Offset From Level", "700");
    key(&mut h, Key::Enter);
    assert_eq!((number(&h, id, "bottom"), number(&h, id, "top")), (700.0, 1700.0));
    choose(&mut h, "Cast Shadows", "Never");
    assert_eq!(field(&h, id, "shadow")["cast"], json!("off"));
    pick(&mut h, Role::CheckBox, "Receive Shadows");
    assert_eq!(field(&h, id, "shadow"), json!({"cast": "off", "receive": false}));
}

#[test]
fn a_plan_shows_it_as_floor_plan_display_says() {
    use openarchistudio_core::project_layers::Representation as R;
    let mut h = app("");
    let id = drawn(&mut h, Method::Rectangle, &[CORNERS[0], CORNERS[2]]);
    for (option, display) in [("Cut only", R::Cut), ("Outlines only", R::Outlines), ("Overhead all", R::Overhead)] {
        if h.query_by_label(option).is_none() {
            list_field(&h, "Floor plan display").click();
            h.run();
        }
        h.get_by_label(option).click();
        h.run();
        assert_eq!(h.state().session.model.plan_symbol(id).unwrap().display, display, "{option}");
    }
}

#[test]
fn modify_morph_converts_combines_and_undoes_in_one_step() {
    let mut h = app(r#"wall {"points": [[0,0],[4000,0]], "height": 3000}
morph {"boundary": [[0,2000],[2000,2000],[2000,4000],[0,4000]], "height": 1000}
morph {"boundary": [[1000,2000],[3000,2000],[3000,4000],[1000,4000]], "height": 1000}"#);
    let (wall, morphs) = (ids(&h, "wall"), ids(&h, "morph"));
    h.state_mut().selection = wall.clone();
    h.run();
    let offered = |h: &Harness<BimApp>, a: Action| h.state().context_items().iter().flatten().any(|i| i.action == a);
    assert!(offered(&h, Action::Morph(Some(Modify::Convert))) && !offered(&h, Action::Morph(None)));
    h.state_mut().modify_morph(Modify::Convert);
    h.run();
    assert!(ids(&h, "wall").is_empty() && ids(&h, "morph").len() == 3, "{}", h.state().status.text);
    h.state_mut().selection = morphs.clone();
    h.run();
    assert!(offered(&h, Action::Morph(None)));
    h.state_mut().modify_morph(Modify::Combine("union"));
    assert_eq!((number(&h, morphs[0], "volume_m3"), h.state().selection.clone()), (6.0, vec![morphs[0]]), "{}", h.state().status.text);
    h.state_mut().run("undo", json!({}));
    assert_eq!(number(&h, morphs[0], "volume_m3"), 4.0);
    h.state_mut().selection = morphs.clone();
    h.state_mut().modify_morph(Modify::Edges("hidden"));
    let hidden = |h: &Harness<BimApp>, id: Id| {
        let m = &h.state().session.model;
        crate::morph::edges(m.morph(id).unwrap(), m).is_empty()
    };
    assert!(hidden(&h, morphs[0]) && hidden(&h, morphs[1]));
    h.state_mut().run("undo", json!({}));
    assert!(!hidden(&h, morphs[0]) && !hidden(&h, morphs[1]), "both in one step");
}

/// A block 4 m by 3 m, 1 m high, selected in the 3D view.
fn block3d() -> (Harness<'static, BimApp>, Id) {
    let mut h = app(r#"morph {"boundary": [[0,0],[4000,0],[4000,3000],[0,3000]], "height": 1000}"#);
    press(&mut h, "Default 3D View");
    let id = ids(&h, "morph")[0];
    h.state_mut().selection = vec![id];
    h.run();
    (h, id)
}

fn rest3(h: &mut Harness<BimApp>, at: [f64; 3]) {
    let at = h.state().screen3(at);
    h.hover_at(at);
    h.run_steps(16);
}

fn click3(h: &mut Harness<BimApp>, at: [f64; 3]) {
    let at = h.state().screen3(at);
    click_at(h, at);
}

fn typed(h: &mut Harness<BimApp>, text: &str) {
    for c in text.chars() {
        deliver(h, vec![Event::Text(c.to_string())]);
    }
}

const TOP: [f64; 3] = [2000.0, 1500.0, 1000.0];

#[test]
fn in_3d_a_face_clicked_is_pushed_with_no_button_held_until_the_next_click() {
    let (mut h, id) = block3d();
    click3(&mut h, TOP);
    assert!(h.state().editing_contour(), "{}", h.state().status.text);
    rest3(&mut h, [2000.0, 1500.0, 2000.0]);
    assert_eq!(number(&h, id, "volume_m3"), 12.0, "nothing is changed until the second click");
    click3(&mut h, [2000.0, 1500.0, 2000.0]);
    assert!((number(&h, id, "top") - 2000.0).abs() <= 8.0, "{}", number(&h, id, "top"));
    assert!(!h.state().editing_contour() && h.state().selection == [id]);
    h.state_mut().run("undo", json!({}));
    assert_eq!(number(&h, id, "volume_m3"), 12.0, "one step");
}

#[test]
fn in_3d_a_number_typed_and_enter_end_an_edit_and_escape_lets_it_go() {
    let (mut h, id) = block3d();
    click3(&mut h, TOP);
    rest3(&mut h, [2000.0, 1500.0, 1700.0]);
    typed(&mut h, "500");
    key(&mut h, Key::Enter);
    assert_eq!(number(&h, id, "volume_m3"), 18.0, "{}", h.state().status.text);
    // Down, the number is taken off.
    click3(&mut h, [2000.0, 1500.0, 1500.0]);
    rest3(&mut h, [2000.0, 1500.0, 900.0]);
    typed(&mut h, "250");
    key(&mut h, Key::Enter);
    assert_eq!(number(&h, id, "volume_m3"), 15.0, "{}", h.state().status.text);
    click3(&mut h, [2000.0, 1500.0, 1250.0]);
    rest3(&mut h, [2000.0, 1500.0, 3000.0]);
    key(&mut h, Key::Escape);
    assert!(!h.state().editing_contour() && h.state().selection == [id]);
    // A second click where the first was changes nothing.
    click3(&mut h, [2000.0, 1500.0, 1250.0]);
    click3(&mut h, [2000.0, 1500.0, 1250.0]);
    assert!(!h.state().editing_contour());
    assert_eq!(number(&h, id, "volume_m3"), 15.0);
}

#[test]
fn in_3d_a_node_moves_and_the_panel_by_an_edge_rounds_and_cuts_it() {
    let (mut h, id) = block3d();
    // The corner nearest the default camera, its south-west top.
    click3(&mut h, [0.0, 0.0, 1000.0]);
    rest3(&mut h, [-500.0, -500.0, 1000.0]);
    click3(&mut h, [-500.0, -500.0, 1000.0]);
    assert!(number(&h, id, "volume_m3") > 12.2, "{} {}", number(&h, id, "volume_m3"), h.state().status.text);
    h.state_mut().run("undo", json!({}));
    h.run();
    rest3(&mut h, [2000.0, 0.0, 1000.0]);
    for name in ["Move this part", "Round the edge", "Cut the edge", "Curve edge", "Insert node", "Soft edge", "Hidden edge"] {
        assert!(h.query_by_label(name).is_some(), "{name}: {}", names(&h));
    }
    press(&mut h, "Cut the edge");
    assert!(h.state().editing_contour());
    rest3(&mut h, [2000.0, 300.0, 1000.0]);
    typed(&mut h, "200");
    key(&mut h, Key::Enter);
    assert_eq!((number(&h, id, "faces"), number(&h, id, "volume_m3")), (7.0, 11.92), "{}", h.state().status.text);
    h.state_mut().run("undo", json!({}));
    h.run();
    rest3(&mut h, [2000.0, 0.0, 1000.0]);
    press(&mut h, "Hidden edge");
    let m = &h.state().session.model;
    assert_eq!(crate::morph::edges(m.morph(id).unwrap(), m).len(), 11);
}

#[test]
fn in_3d_a_line_drawn_on_a_face_parts_it_and_a_tube_goes_along_one() {
    let (mut h, id) = block3d();
    rest3(&mut h, TOP);
    press(&mut h, "Draw on the face");
    key(&mut h, Key::Escape);
    assert_eq!(number(&h, id, "faces"), 6.0);
    // What was done last is what a click begins, there.
    for p in [[1000.0, 1000.0, 1000.0], [2000.0, 1000.0, 1000.0], [2000.0, 2000.0, 1000.0], [1000.0, 1000.0, 1000.0]] {
        click3(&mut h, p);
    }
    assert_eq!(number(&h, id, "faces"), 7.0, "{}", h.state().status.text);
    rest3(&mut h, [3000.0, 2500.0, 1000.0]);
    press(&mut h, "Carry the face along a line");
    rest3(&mut h, [3000.0, 2500.0, 1500.0]);
    let at = h.state().screen3([3000.0, 2500.0, 1500.0]);
    click_at(&mut h, at);
    assert!(h.state().editing_contour(), "a line goes on until Enter");
    key(&mut h, Key::Enter);
    assert!((number(&h, id, "top") - 1500.0).abs() <= 8.0, "{} {}", number(&h, id, "top"), h.state().status.text);
}

#[test]
fn in_3d_a_face_takes_a_surface_of_its_own_from_the_panel() {
    let (mut h, id) = block3d();
    rest3(&mut h, TOP);
    let name = h.state().session.model.materials.keys().next().unwrap().clone();
    assert!(h.query_by_label("Push or pull the face").is_some());
    h.state_mut().run("edit_morph", json!({"id": id, "action": "finish", "faces": [0], "material": name}));
    assert!(h.state().session.model.morph(id).unwrap().body.faces[0].finish.is_some());
    // The model changed under the panel, which is of the body as it is now.
    rest3(&mut h, TOP);
    assert!(h.query_by_label("Push or pull the face").is_some());
}

#[test]
fn a_face_finish_moves_separately_and_undo_restores_only_that_face() {
    use crate::transfer::Transfer;
    let (mut h, id) = block3d();
    let name = h.state().session.model.materials.keys().next().unwrap().clone();
    h.state_mut().run("edit_morph", json!({"id":id,"action":"finish","faces":[0],"material":name})).unwrap();
    let before = h.state().session.model.morph(id).unwrap().body.clone();
    h.state_mut().transfer_face(id, 0, Transfer::PickUp);
    h.state_mut().transfer_face(id, 1, Transfer::Inject);
    let morph = h.state().session.model.morph(id).unwrap();
    assert_eq!(morph.body.faces[1].finish.as_deref(), Some(name.as_str()), "{}", h.state().status.text);
    assert_eq!(morph.body.faces[2], before.faces[2]);
    h.state_mut().run("undo", json!({})).unwrap();
    assert_eq!(h.state().session.model.morph(id).unwrap().body, before);
}

#[test]
fn the_plans_panel_goes_with_the_plan() {
    let mut h = app("");
    let id = drawn(&mut h, Method::Rectangle, &[CORNERS[0], CORNERS[2]]);
    let at = h.state().screen(CORNERS[1]);
    h.hover_at(at);
    h.run_steps(16);
    assert!(h.query_by_label("Move node").is_some());
    press(&mut h, "Default 3D View");
    h.run_steps(2);
    assert!(h.query_by_label("Move node").is_none() && h.state().selection == [id]);
}

/// Pictures of a morph being drawn and edited, for looking at (`docs/areas/looking-at-results.md`).
#[test]
#[ignore = "writes pictures"]
fn pictures_of_a_morph() {
    let dir = std::path::PathBuf::from(std::env::var("MORPH_PICTURES").unwrap_or_else(|_| "target/morphs".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut n = 0;
    let mut shot = |h: &mut Harness<BimApp>, name: &str| {
        n += 1;
        h.render().unwrap().save(dir.join(format!("{n}-{name}.png"))).unwrap();
    };
    let mut h = wide(r#"wall {"points": [[-1000,4500],[6000,4500],[6000,-1000]], "height": 3000}"#);
    tool(&mut h, "Morph");
    for p in [P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 3000.0)] {
        click(&mut h, p);
    }
    let at = h.state().screen(P2(1000.0, 3000.0));
    h.hover_at(at);
    h.run_steps(4);
    shot(&mut h, "plan-tool");
    click(&mut h, P2(0.0, 3000.0));
    key(&mut h, Key::Enter);
    let id = ids(&h, "morph")[0];
    shot(&mut h, "plan-selected");
    press(&mut h, "Default 3D View");
    h.state_mut().selection = vec![id];
    h.run();
    rest3(&mut h, TOP);
    shot(&mut h, "face-panel");
    press(&mut h, "Bulge the face");
    rest3(&mut h, [2000.0, 1500.0, 2200.0]);
    shot(&mut h, "face-bulge");
    click3(&mut h, [2000.0, 1500.0, 2200.0]);
    shot(&mut h, "bulged");
    rest3(&mut h, [2000.0, 0.0, 0.0]);
    shot(&mut h, "edge-panel");
}
