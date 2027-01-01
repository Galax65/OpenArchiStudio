//! The action panel of a plan: a contour edited by one click that begins and another that ends, as in Archicad.
use super::*;
use openarchistudio_core::geom;

const SLAB: &str = r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]]}"#;

/// The slab on a plan of its own, selected.
fn slab() -> (Harness<'static, BimApp>, Id) {
    let mut h = app(SLAB);
    let id = ids(&h, "floor")[0];
    h.state_mut().selection = vec![id];
    h.run();
    (h, id)
}

fn area(h: &Harness<BimApp>, id: Id) -> f64 {
    let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!("a floor") };
    geom::area(&f.boundary).abs()
}

fn steps(h: &Harness<BimApp>) -> usize {
    h.state().session.history().len()
}

/// The pointer stays at a model point until the panel would be up.
fn rest(h: &mut Harness<BimApp>, at: P2) {
    let at = h.state().screen(at);
    h.hover_at(at);
    h.run_steps(8);
}

fn typed(h: &mut Harness<BimApp>, text: &str) {
    for c in text.chars() {
        deliver(h, vec![Event::Text(c.to_string())]);
    }
}

#[test]
fn polygon_buttons_cut_a_hole_with_either_rectangle_or_a_closed_path() {
    for (mode, points) in [
        ("Rectangle aligned to view", vec![(1000., 1000.), (3000., 2500.)]),
        ("Rotated rectangle", vec![(1000., 1000.), (3000., 1500.), (2500., 3000.)]),
        ("Polygon", vec![(1000., 1000.), (3000., 1000.), (2000., 2500.), (1000., 1000.)]),
    ] {
        let (mut h, id) = slab();
        let before = steps(&h);
        click(&mut h, P2(3000., 0.));
        for label in ["Subtract from polygon", mode] {
            let r = h.state().contour_bounds().unwrap();
            h.query_all_by_label(label).find(|b| r.contains(b.rect().center())).unwrap().click();
            h.run_steps(4);
        }
        for (x, y) in points {
            assert_eq!(steps(&h), before, "{mode} committed before [{x},{y}]");
            if let Ok(dir) = std::env::var("OPENARCHISTUDIO_CANVAS_OVERLAPS_DUMP") {
                rest(&mut h, P2(x, y));
                h.render().unwrap().save(std::path::Path::new(&dir).join(format!("cut-{mode}.png"))).unwrap();
            }
            click(&mut h, P2(x, y));
        }
        assert_eq!(steps(&h), before + 1, "{mode}: {}", h.state().status.text);
        let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!() };
        assert_eq!(f.openings.len(), 1);
        assert_eq!(f.openings[0].len(), if mode == "Polygon" { 3 } else { 4 });
    }
}

#[test]
fn a_node_clicked_follows_the_pointer_with_no_button_held_and_the_next_click_puts_it_down() {
    let (mut h, id) = slab();
    let before = steps(&h);
    click(&mut h, P2(6000.0, 4000.0));
    assert!(h.state().editing_contour(), "{}", h.state().status.text);
    rest(&mut h, P2(6000.0, 2000.0));
    assert!((area(&h, id) - 24e6).abs() < 1.0, "nothing is changed until the second click");
    click(&mut h, P2(6000.0, 2000.0));
    assert!(!h.state().editing_contour());
    assert!((area(&h, id) - 18e6).abs() < 1.0, "{}", area(&h, id));
    assert_eq!((steps(&h), h.state().selection.clone()), (before + 1, vec![id]), "one step, and it stays selected");
}

#[test]
fn the_panel_comes_up_by_a_corner_and_its_icons_change_what_the_edit_does_without_ending_it() {
    let (mut h, id) = slab();
    assert!(h.query_by_label("Round the corner").is_none());
    rest(&mut h, P2(6000.0, 4000.0));
    for name in ["Move node", "Round the corner", "Cut the corner", "Remove node", "Offset all edges"] {
        assert!(h.query_by_label(name).is_some(), "{name}");
    }
    // The first click begins; an icon is no second one.
    click(&mut h, P2(6000.0, 4000.0));
    h.get_by_label("Round the corner").click();
    h.run_steps(3);
    assert!(h.state().editing_contour() && (area(&h, id) - 24e6).abs() < 1.0);
    h.get_by_label("Cut the corner").click();
    h.run_steps(3);
    assert!(h.state().editing_contour());
    // A number typed and Enter end it as a click does.
    typed(&mut h, "1000");
    key(&mut h, Key::Enter);
    assert!(!h.state().editing_contour(), "{}", h.state().status.text);
    assert!((area(&h, id) - 23.5e6).abs() < 1.0, "{}", area(&h, id));
}

#[test]
fn every_corner_is_rounded_when_the_panel_says_so() {
    let (mut h, id) = slab();
    rest(&mut h, P2(0.0, 0.0));
    h.get_by_label("Round the corner").click();
    h.run_steps(3);
    h.get_by_label("All corners").click();
    h.run_steps(3);
    typed(&mut h, "500");
    key(&mut h, Key::Enter);
    let round = 24e6 - 4.0 * 0.25e6 * (1.0 - std::f64::consts::PI / 4.0);
    assert!((area(&h, id) - round).abs() < 5e3, "{}: {}", area(&h, id), h.state().status.text);
}

#[test]
fn an_edge_is_moved_given_a_node_and_bent() {
    let (mut h, id) = slab();
    click(&mut h, P2(6000.0, 1500.0));
    assert!(h.state().editing_contour());
    click(&mut h, P2(7000.0, 1500.0));
    assert!((area(&h, id) - 28e6).abs() < 1.0, "the edge beside itself: {}", area(&h, id));
    rest(&mut h, P2(3000.0, 4000.0));
    h.get_by_label("Insert node").click();
    h.run_steps(3);
    click(&mut h, P2(3000.0, 4500.0));
    assert!((area(&h, id) - 29.75e6).abs() < 1e4, "a node in it: {}", area(&h, id));
    // What was done last at an edge is what the next click there does.
    click(&mut h, P2(3500.0, 0.0));
    click(&mut h, P2(3500.0, -1000.0));
    assert!((area(&h, id) - 33.25e6).abs() < 1e4, "{}", area(&h, id));
}

#[test]
fn escape_lets_the_edit_go_and_a_double_click_changes_nothing() {
    let (mut h, id) = slab();
    let before = steps(&h);
    click(&mut h, P2(6000.0, 4000.0));
    rest(&mut h, P2(8000.0, 6000.0));
    typed(&mut h, "7");
    key(&mut h, Key::Escape);
    assert!(h.state().editing_contour(), "the number goes first");
    key(&mut h, Key::Escape);
    assert!(!h.state().editing_contour() && h.state().selection == [id]);
    click(&mut h, P2(6000.0, 4000.0));
    click(&mut h, P2(6000.0, 4000.0));
    assert!(!h.state().editing_contour());
    assert_eq!((steps(&h), area(&h, id).round()), (before, 24e6));
}

#[test]
fn an_edit_that_cant_be_made_says_why_and_goes_on() {
    let (mut h, id) = slab();
    click(&mut h, P2(6000.0, 1500.0));
    click(&mut h, P2(-1500.0, 1700.0));
    assert!(h.state().editing_contour() && h.state().status.error, "past the other side there is no slab");
    click(&mut h, P2(5000.0, 1500.0));
    assert!((area(&h, id) - 20e6).abs() < 1.0, "{}", area(&h, id));
}

#[test]
fn a_held_slab_edge_changes_one_side_and_keeps_the_opposite_edge() {
    let (mut h, id) = slab();
    let (a, b) = (h.state().screen(P2(3000., 4000.)), h.state().screen(P2(3000., 5000.)));
    deliver(&mut h, vec![Event::PointerMoved(a), button(a, true)]);
    deliver(&mut h, vec![Event::PointerMoved(b)]);
    assert!(h.state().editing_contour());
    deliver(&mut h, vec![button(b, false)]);
    h.run();
    assert!((area(&h, id) - 30e6).abs() < 1., "{}", area(&h, id));
    let Some(Element::Floor(f)) = h.state().session.model.elements.get(id) else { panic!("a floor") };
    assert!(f.boundary.contains(&P2(0., 0.)) && f.boundary.contains(&P2(6000., 0.)));
    h.state_mut().run("undo", json!({}));
    assert!((area(&h, id) - 24e6).abs() < 1.);
}

#[test]
fn a_node_pressed_and_held_is_moved_as_before() {
    let (mut h, id) = slab();
    let (a, b) = (h.state().screen(P2(6000.0, 4000.0)), h.state().screen(P2(8000.0, 4000.0)));
    deliver(&mut h, vec![Event::PointerMoved(a), button(a, true)]);
    deliver(&mut h, vec![Event::PointerMoved(a + vec2(12.0, -12.0))]);
    deliver(&mut h, vec![Event::PointerMoved(b)]);
    assert!(h.state().editing_contour());
    deliver(&mut h, vec![button(b, false)]);
    h.run();
    assert!((area(&h, id) - 28e6).abs() < 1.0, "{}", area(&h, id));
}

#[test]
fn the_panel_comes_up_by_what_isnt_selected_once_the_pointer_stays_and_goes_once_it_leaves() {
    let mut h = app(r#"wall {"points": [[0,0],[6000,0]]}"#);
    let wall = ids(&h, "wall")[0];
    rest(&mut h, P2(3000.0, 0.0));
    assert!(h.query_by_label("Curve edge").is_some(), "{}", names(&h));
    assert!(h.state().selection.is_empty());
    rest(&mut h, P2(3000.0, 4500.0));
    assert!(h.query_by_label("Curve edge").is_none());
    rest(&mut h, P2(3000.0, 0.0));
    h.get_by_label("Curve edge").click();
    h.run_steps(3);
    assert_eq!(h.state().selection, [wall]);
    click(&mut h, P2(3000.0, 1500.0));
    assert!(h.state().session.model.wall(wall).unwrap().arc.abs() > 60.0);
}

#[test]
fn a_wall_is_moved_from_the_panel_by_the_point_the_panel_is_at() {
    let mut h = app(r#"wall {"points": [[0,0],[6000,0]]}"#);
    let wall = ids(&h, "wall")[0];
    h.state_mut().selection = vec![wall];
    h.run();
    rest(&mut h, P2(6000.0, 0.0));
    let at = h.state().contour_bounds().expect("the panel is up").center();
    let row = h.query_all_by_label("Move").filter(|n| (n.rect().center().y - at.y).abs() < 20.0).map(|n| n.rect().center()).next();
    deliver(&mut h, {
        let p = row.expect("Move is on it");
        vec![Event::PointerMoved(p), button(p, true), button(p, false)]
    });
    h.run_steps(3);
    assert!(matches!(h.state().tool, Tool::Move(Some(_))), "{:?}", h.state().tool);
    click(&mut h, P2(6000.0, 1000.0));
    let w = h.state().session.model.wall(wall).unwrap();
    assert_eq!((w.start, w.end), (P2(0.0, 1000.0), P2(6000.0, 1000.0)));
}

#[test]
fn plan_move_preview_keeps_openings_on_their_wall_until_commit_and_undo() {
    let mut h = app(r#"wall {"points": [[0,0],[6000,0]]}
                       door {"at": [1500,0]}
                       window {"at": [4500,0]}"#);
    let wall = ids(&h, "wall")[0];
    let door = ids(&h, "door")[0];
    let window = ids(&h, "window")[0];
    let before = steps(&h);
    let check = |h: &Harness<BimApp>, y| {
        let m = &h.state().session.model;
        let w = m.wall(wall).unwrap();
        assert_eq!((w.start, w.end), (P2(0., y), P2(6000., y)));
        for (id, offset) in [(door, 1500.), (window, 4500.)] {
            let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) else { panic!("opening") };
            assert_eq!((o.host, o.offset), (m.guid(wall), offset));
        }
    };
    h.state_mut().selection = vec![wall];
    h.state_mut().tool = Tool::Move(Some(P2(6000., 0.)));
    h.run();
    rest(&mut h, P2(6000., 500.));
    check(&h, 0.);
    assert_eq!(steps(&h), before);
    click(&mut h, P2(6000., 1000.));
    check(&h, 1000.);
    assert_eq!(steps(&h), before + 1);
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    check(&h, 0.);
}

#[test]
fn a_grip_clicked_stays_in_hand_and_the_next_click_puts_it_down_or_escape_puts_it_back() {
    let mut h = app(r#"grid {"start": [0,0], "end": [0,8000]}"#);
    let id = ids(&h, "grid")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let ends = |h: &Harness<BimApp>| match h.state().session.model.elements.get(id) {
        Some(Element::Grid(g)) => (g.start, g.end),
        _ => panic!("a grid"),
    };
    let click = |h: &mut Harness<BimApp>, p: P2| {
        let at = h.state().screen(p);
        window_click(h, at);
    };
    let before = ends(&h);
    click(&mut h, before.1);
    assert!(h.state().canvas.holding(), "the button is up and the end is in hand");
    rest(&mut h, P2(3000.0, 9000.0));
    assert_eq!(ends(&h), before);
    let escape = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    deliver(&mut h, vec![escape(true), escape(false)]);
    assert!(!h.state().canvas.holding());
    assert_eq!((ends(&h), h.state().selection.clone()), (before, vec![id]), "Escape puts it back");
    click(&mut h, before.1);
    rest(&mut h, P2(3000.0, 9000.0));
    click(&mut h, P2(3000.0, 9000.0));
    assert!(!h.state().canvas.holding());
    assert!(ends(&h).1.dist(P2(3000.0, 9000.0)) < 200.0, "{:?}", ends(&h));
    // Held down and moved, it is a drag as ever.
    let was = ends(&h);
    let (a, b) = (h.state().screen(was.1), h.state().screen(P2(0.0, 7000.0)));
    deliver(&mut h, vec![Event::PointerMoved(a), button(a, true)]);
    for k in [0.3, 0.7, 1.0] {
        deliver(&mut h, vec![Event::PointerMoved(a + (b - a) * k)]);
    }
    deliver(&mut h, vec![button(b, false)]);
    h.run();
    assert!(!h.state().canvas.holding() && ends(&h).1.dist(P2(0.0, 7000.0)) < 200.0, "{:?}", ends(&h));
}

#[test]
fn a_curves_own_points_are_taken_by_a_click_and_put_down_by_the_next() {
    let mut h = app(r#"detail_line {"fit": [[0,0],[2000,3000],[4000,0],[6000,3000]]}"#);
    let id = ids(&h, "line")[0];
    h.state_mut().selection = vec![id];
    h.run();
    let through = |h: &Harness<BimApp>| crate::draw::element_curve(&h.state().session.model, id).unwrap().handles();
    let before = through(&h);
    let taken = *before.iter().find(|p| p.dist(P2(2000.0, 3000.0)) < 1.0).expect("a point it passes through");
    let at = h.state().screen(taken);
    window_click(&mut h, at);
    assert!(h.state().editing_contour(), "the button is up and the point is in hand");
    let to = P2(2600.0, 1500.0);
    let at = h.state().screen(to);
    window_click(&mut h, at);
    assert!(!h.state().editing_contour());
    let after = through(&h);
    assert_eq!(after.len(), before.len());
    assert!(after.iter().any(|p| p.dist(to) < 200.0) && after.iter().all(|p| p.dist(taken) > 200.0), "{after:?}");
}

#[test]
fn the_panel_of_an_edit_comes_along_behind_the_pointer_and_stands_still_near_it() {
    let (mut h, _) = slab();
    click(&mut h, P2(0.0, 0.0));
    h.run_steps(2);
    let first = h.state().contour_bounds().expect("the panel is up");
    let move_to = |h: &mut Harness<BimApp>, p: Pos2| {
        h.hover_at(p);
        h.run_steps(3);
        h.state().contour_bounds().expect("it stays up")
    };
    assert_eq!(move_to(&mut h, first.center()).min, first.min, "it is reached where it was");
    let far = h.state().screen(P2(6000.0, 4000.0));
    let then = move_to(&mut h, far);
    assert!(
        !then.contains(far) && then.distance_to_pos(far) <= 112.0 && then.min.distance(first.min) > 100.0,
        "{first:?} {then:?} {far:?}"
    );
}
