//! `edit_contour`: a contour edited by its nodes and edges, whatever element it is of.
use openarchistudio_core::curves::Curve;
use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::{Element, Floor};
use serde_json::{Value, json};

const SLAB: &str = r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]]}"#;

fn made(script: &str, category: &str) -> (Session, Vec<Id>) {
    let mut s = Session::new();
    s.script(script).unwrap();
    let ids = s.model.elements.iter().filter(|(_, e)| e.category() == category).map(|(id, _)| *id).collect();
    (s, ids)
}

fn floor(s: &Session, id: Id) -> &Floor {
    let Some(Element::Floor(f)) = s.model.elements.get(id) else { panic!("a floor") };
    f
}

fn area(s: &Session, id: Id) -> f64 {
    let f = floor(s, id);
    geom::area(&f.boundary).abs() - f.openings.iter().map(|h| geom::area(h).abs()).sum::<f64>()
}

fn edit(s: &mut Session, id: Id, mut p: Value) -> Result<Value, String> {
    p["id"] = json!(id);
    s.execute("edit_contour", &p)
}

#[test]
fn a_slabs_corner_is_rounded_its_edge_moved_and_each_is_an_undo_step() {
    let (mut s, ids) = made(SLAB, "floor");
    let id = ids[0];
    let guid = s.model.guid(id);
    let r = edit(&mut s, id, json!({"node": [6000, 4000], "action": "fillet", "to": [5000, 3000], "value": 1000})).unwrap();
    assert_eq!(r["value"], json!(1000.0));
    assert!((area(&s, id) - (24e6 - 1e6 * (1. - std::f64::consts::PI / 4.))).abs() < 2e3);
    assert_eq!(floor(&s, id).sketch.len(), 5, "an arc is kept as an arc, not as its chords");
    // The edge below the arc moves out, and the arc's circle is run on to meet it.
    edit(&mut s, id, json!({"edge": [3000, 0], "action": "offset_edge", "to": [3000, -500]})).unwrap();
    assert!((area(&s, id) - (27e6 - 1e6 * (1. - std::f64::consts::PI / 4.))).abs() < 2e3);
    assert_eq!(s.model.guid(id), guid);
    s.execute("undo", &json!({})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert!((area(&s, id) - 24e6).abs() < 1.);
    s.execute("redo", &json!({})).unwrap();
    assert!(area(&s, id) < 24e6 - 1e5);
}

#[test]
fn an_openings_corner_and_an_unmarked_pick_are_told_apart() {
    let (mut s, ids) = made(
        r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]], "openings": [[[1000,1000],[2000,1000],[2000,2000],[1000,2000]]]}"#,
        "floor",
    );
    let id = ids[0];
    edit(&mut s, id, json!({"node": [2000, 2000], "action": "move_node", "to": [3000, 3000]})).unwrap();
    assert!((area(&s, id) - 22e6).abs() < 1., "{}", area(&s, id));
    let listed = edit(&mut s, id, json!({})).unwrap();
    assert_eq!((listed["nodes"].as_array().unwrap().len(), listed["edges"].as_array().unwrap().len()), (8, 8));
    let there = edit(&mut s, id, json!({"node": [0, 0]})).unwrap();
    assert_eq!(there["actions"], json!(["move_node", "fillet", "chamfer", "remove_node", "offset_all"]));
    let why = edit(&mut s, id, json!({"node": [500, 500], "action": "move_node", "to": [0, 0]})).unwrap_err();
    assert!(why.contains("no node"), "{why}");
    let why = edit(&mut s, id, json!({"node": [0, 0], "action": "curve_edge", "to": [0, 0]})).unwrap_err();
    assert!(why.contains("one of move_node"), "{why}");
    // An outline that would cross itself is refused, and nothing changed.
    assert!(edit(&mut s, id, json!({"node": [0, 0], "action": "move_node", "to": [9000, 9000]})).is_err());
    assert!((area(&s, id) - 22e6).abs() < 1.);
}

#[test]
fn a_polyline_stays_one_line_and_a_circle_grows() {
    let (mut s, ids) =
        made("detail_line {\"points\": [[0,0],[2000,0],[2000,2000]]}\ndetail_line {\"centre\": [9000,0], \"radius\": 500}", "line");
    let curve = |s: &Session, id: Id| match s.model.elements.get(id) {
        Some(Element::DetailLine(l)) => l.curve.clone(),
        _ => panic!("a detail line"),
    };
    let (poly, circle) = if curve(&s, ids[0]).is_poly() { (ids[0], ids[1]) } else { (ids[1], ids[0]) };
    edit(&mut s, poly, json!({"node": [2000, 0], "action": "chamfer", "to": [1500, 0]})).unwrap();
    assert_eq!(curve(&s, poly).vertices(), [P2(0., 0.), P2(1500., 0.), P2(2000., 500.), P2(2000., 2000.)]);
    edit(&mut s, poly, json!({"node": [2000, 2000], "action": "remove_node"})).unwrap();
    assert_eq!(curve(&s, poly).vertices().len(), 3, "an end goes with its segment");
    edit(&mut s, circle, json!({"edge": [9500, 0], "action": "offset_edge", "to": [9800, 0]})).unwrap();
    assert_eq!(curve(&s, circle), Curve::Circle { centre: P2(9000., 0.), radius: 800. });
}

#[test]
fn a_walls_line_is_moved_split_bent_and_rounded_with_the_wall_it_meets() {
    let (mut s, ids) = made(r#"wall {"points": [[0,0],[6000,0],[6000,4000]]}"#, "wall");
    let wall = |s: &Session, id: Id| s.model.wall(id).unwrap().clone();
    let (a, b) = if wall(&s, ids[0]).start == P2(0., 0.) { (ids[0], ids[1]) } else { (ids[1], ids[0]) };
    let r = edit(&mut s, a, json!({"node": [6000, 0], "action": "fillet", "to": [5500, 500], "value": 1000})).unwrap();
    let round = wall(&s, r["id"].as_u64().unwrap());
    assert!((round.arc.abs() - 90.).abs() < 1e-3, "{}", round.arc);
    assert_eq!(wall(&s, a).end, P2(5000., 0.));
    s.execute("undo", &json!({})).unwrap();
    // Its corner goes with the wall that meets it there.
    edit(&mut s, a, json!({"node": [6000, 0], "action": "move_node", "to": [7000, 0]})).unwrap();
    assert_eq!((wall(&s, a).end, wall(&s, b).start), (P2(7000., 0.), P2(7000., 0.)));
    // An edge takes a node: the wall is two.
    let r = edit(&mut s, a, json!({"edge": [3000, 0], "action": "add_node", "to": [3000, -1000]})).unwrap();
    let parts: Vec<Id> = r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert_eq!((wall(&s, parts[0]).end, wall(&s, parts[1]).start), (P2(3000., -1000.), P2(3000., -1000.)));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(_))).count(), 2, "one step made it, one undoes it");
    edit(&mut s, b, json!({"edge": [6500, 2000], "action": "curve_edge", "to": [8000, 2000]})).unwrap();
    let bent = wall(&s, b);
    assert!((bent.start, bent.end) == (P2(7000., 0.), P2(6000., 4000.)) && bent.arc.abs() > 90., "{}", bent.arc);
    edit(&mut s, b, json!({"edge": [8000, 2000], "action": "straighten_edge"})).unwrap();
    assert_eq!(wall(&s, b).arc, 0.);
}

#[test]
fn a_pinned_or_a_shapeless_element_is_refused() {
    let (mut s, ids) = made(SLAB, "floor");
    s.execute("pin", &json!({"ids": [ids[0]]})).unwrap();
    assert!(edit(&mut s, ids[0], json!({"node": [0, 0], "action": "move_node", "to": [-100, 0]})).unwrap_err().contains("pin"));
    let level = *s.model.elements.iter().find(|(_, e)| matches!(e, Element::Level(_))).unwrap().0;
    assert!(edit(&mut s, level, json!({})).unwrap_err().contains("it takes a floor"));
}
