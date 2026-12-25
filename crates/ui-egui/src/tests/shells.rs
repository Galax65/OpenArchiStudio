//! The Shell tool: its methods clicked on a plan, the shell's Properties, its layers in Type Properties, and its profile and
//! boundary drawn again.
use super::*;
use openarchistudio_core::shells::tool::{Method, Shape};

fn drawn(h: &mut Harness<BimApp>, method: Method, shape: Shape, clicks: &[P2]) -> Id {
    let before = ids(h, "shell");
    tool(h, "Shell");
    h.state_mut().shell_method = method;
    h.state_mut().shell_shape = shape;
    h.run();
    for p in clicks {
        click(h, *p);
    }
    let made: Vec<Id> = ids(h, "shell").into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(made.len(), 1, "{method:?} {shape:?}: {}", h.state().status.text);
    assert_eq!(h.state().selection, made, "finished, the shell is selected");
    made[0]
}

fn number(h: &Harness<BimApp>, id: Id, key: &str) -> f64 {
    field(h, id, key).as_f64().unwrap_or(f64::NAN)
}

#[test]
fn each_method_takes_its_clicks_and_makes_a_shell() {
    let mut h = app("");
    let vault = drawn(&mut h, Method::Extruded, Shape::Arched, &[P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 5000.0)]);
    assert!((number(&h, vault, "area_m2") - std::f64::consts::TAU * 5.0).abs() < 0.05, "{}", element_json(&h.state().session.model, vault));
    assert_eq!(field(&h, vault, "sweep"), json!({"kind": "extruded", "along": [0.0, 5000.0, 0.0]}));
    let undone = |mut h: Harness<BimApp>| {
        h.state_mut().run("undo", json!({}));
        assert!(ids(&h, "shell").is_empty(), "one step");
    };
    undone(h);
    let mut h = app("");
    let dome = drawn(&mut h, Method::Revolved, Shape::Arched, &[P2(2000.0, 2000.0), P2(4000.0, 2000.0)]);
    assert_eq!(field(&h, dome, "sweep")["turn"], json!(360.0));
    undone(h);
    let mut h = app("");
    // Both lines drawn the same way, so the slopes over them are parallel.
    let sheet = [P2(0.0, 0.0), P2(4000.0, 0.0), P2(0.0, 2000.0), P2(4000.0, 2000.0)];
    let ruled = drawn(&mut h, Method::Ruled, Shape::Slanted, &sheet);
    assert_eq!(field(&h, ruled, "sweep")["kind"], "ruled");
    undone(h);
}

#[test]
fn a_wrong_height_is_said_and_makes_nothing() {
    let mut h = app("");
    tool(&mut h, "Shell");
    type_into(&mut h, "Height:", "0");
    for p in [P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 5000.0)] {
        click(&mut h, p);
    }
    assert!(ids(&h, "shell").is_empty() && h.state().status.error, "{}", h.state().status.text);
}

#[test]
fn its_properties_change_it() {
    let mut h = app("");
    let id = drawn(&mut h, Method::Extruded, Shape::Flat, &[P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 5000.0)]);
    type_into(&mut h, "Length", "3000");
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, id, "sweep")["along"], json!([0.0, 3000.0, 0.0]));
    assert!(h.query_by_label("Sweep Angle").is_none(), "an extruded one doesn't turn");
    assert!(h.query_by_label("Edge Angle").is_none(), "its edges are square to it");
    type_into(&mut h, "Tilt", "30");
    key(&mut h, Key::Enter);
    assert!((number(&h, id, "top") - (1500.0 + 200.0 * 30f64.to_radians().cos())).abs() < 0.1, "{}", field(&h, id, "top"));
}

#[test]
fn a_plan_shows_its_cut_or_its_outlines_only() {
    use openarchistudio_core::project_layers::Representation;
    let mut h = app("");
    let id = drawn(&mut h, Method::Extruded, Shape::Arched, &[P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 5000.0)]);
    for (option, display) in [("Outlines only", Representation::Outlines), ("Projected", Representation::Projected)] {
        // The list stays open after a choice made without the pointer.
        if h.query_by_label(option).is_none() {
            h.get_by_role_and_label(Role::ComboBox, "Floor plan display").click_accesskit();
            h.run();
        }
        h.get_by_label(option).click_accesskit();
        h.run();
        assert_eq!(h.state().session.model.plan_symbol(id).map(|s| s.display), Some(display), "{}", h.state().status.text);
    }
}

#[test]
fn its_boundary_and_its_profile_are_drawn_again() {
    let mut h = app("");
    let id = drawn(&mut h, Method::Extruded, Shape::Arched, &[P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 5000.0)]);
    let whole = number(&h, id, "area_m2");
    let menu = |h: &mut Harness<BimApp>, item: &str| {
        let on_it = h.state().screen(P2(2000.0, 2500.0));
        right_click_at(h, on_it);
        press(h, item);
    };
    menu(&mut h, "Edit Boundary");
    let sketch = h.state_mut().sketch.as_mut().unwrap();
    assert_eq!(sketch.lines.len(), 4, "its edge from above");
    let corners = [P2(1000.0, 1000.0), P2(3000.0, 1000.0), P2(3000.0, 2000.0), P2(1000.0, 2000.0)];
    sketch.lines.extend(openarchistudio_core::sketch::lines_of(&corners, &[]));
    h.run();
    press(&mut h, "Finish contour · Enter");
    assert!(h.state().sketch.is_none(), "{}", h.state().status.text);
    assert_eq!(field(&h, id, "holes").as_array().map(Vec::len), Some(1));
    let least = 2.0 * 2.0 * 0.5f64.asin();
    assert!((whole - number(&h, id, "area_m2") - least).abs() < 0.05);
    menu(&mut h, "Edit Profile");
    assert_eq!(h.state().sheet, Sheet::View3D);
    let sketch = h.state_mut().sketch.as_mut().unwrap();
    assert_eq!(sketch.lines.len(), 1, "one arc");
    sketch.lines = vec![openarchistudio_core::sketch::SketchLine::new(P2(0.0, 0.0), P2(4000.0, 1000.0))];
    h.run();
    press(&mut h, "Finish contour · Enter");
    assert!(h.state().sketch.is_none(), "{}", h.state().status.text);
    assert_eq!(field(&h, id, "profile"), json!({"points": [[0.0, 0.0], [4000.0, 1000.0]]}));
    assert_eq!(field(&h, id, "holes").as_array().map(Vec::len), Some(1), "its opening stays");
}
