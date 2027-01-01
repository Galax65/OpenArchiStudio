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
fn polygon_edits_join_shared_sides_cut_holes_and_keep_the_same_slab() {
    let (mut s, ids) = made(SLAB, "floor");
    let id = ids[0];
    let guid = s.model.guid(id);
    for (action, polygon, expected) in [
        ("add_polygon", json!([[1000, 0], [1000, -1000], [3000, -1000], [3000, 0]]), 26e6),
        ("subtract_polygon", json!([[5000, 1000], [7000, 1000], [7000, 3000], [5000, 3000]]), 24e6),
        ("subtract_polygon", json!([[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]), 23e6),
        ("add_polygon", json!([[900, 900], [2100, 900], [2100, 2100], [900, 2100]]), 24e6),
    ] {
        edit(&mut s, id, json!({"action":action,"polygon":polygon})).unwrap();
        assert!((area(&s, id) - expected).abs() < 1.);
        assert_eq!(s.model.guid(id), guid);
    }
    assert!(edit(&mut s, id, json!({"action":"add_polygon","polygon":[[8000,0],[9000,0],[9000,1000]]})).is_err());
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(floor(&s, id).openings.len(), 1);
}

#[test]
fn tangent_from_either_end_keeps_the_ends_and_creates_the_same_arc() {
    for (pick, to) in [(300, 3000), (5700, 3000)] {
        let (mut s, ids) = made(SLAB, "floor");
        let id = ids[0];
        let r = edit(&mut s, id, json!({"action":"tangent_edge","edge":[pick,0],"to":[to,-3000]})).unwrap();
        assert!((r["value"].as_f64().unwrap() - 3000. * 2f64.sqrt()).abs() < 0.01);
        assert!(area(&s, id) > 24e6);
        assert_eq!(floor(&s, id).sketch.len(), 4);
    }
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

/// The points of an element's straight outline or path.
fn points(s: &Session, id: Id) -> Vec<P2> {
    match s.model.elements.get(id) {
        Some(Element::PropertyLine(l)) => l.points.clone(),
        Some(Element::Toposolid(t)) => t.boundary.clone(),
        Some(Element::Mass(m)) => m.boundary.clone(),
        Some(Element::Railing(r)) => r.path.clone(),
        Some(Element::RoomSeparator(l)) => vec![l.start, l.end],
        Some(e) => e.run().map(|r| vec![r.start, r.end]).unwrap(),
        None => panic!("no {id}"),
    }
}

#[test]
fn an_outline_and_a_path_of_straight_edges_stay_straight() {
    let square = "[[0,0],[6000,0],[6000,4000],[0,4000]]";
    let script = format!(
        "property_line {{\"points\": {square}}}\nmass {{\"boundary\": {square}, \"height\": 3000}}\ntoposolid {{\"boundary\": {square}}}"
    );
    let mut s = Session::new();
    s.script(&script).unwrap();
    let of = |s: &Session, f: fn(&Element) -> bool| s.model.elements.iter().find(|(_, e)| f(e)).map(|(id, _)| *id).unwrap();
    for id in [
        of(&s, |e| matches!(e, Element::PropertyLine(_))),
        of(&s, |e| matches!(e, Element::Mass(_))),
        of(&s, |e| matches!(e, Element::Toposolid(_))),
    ] {
        let there = edit(&mut s, id, json!({"node": [6000, 4000]})).unwrap();
        assert_eq!(there["actions"], json!(["move_node", "chamfer", "remove_node", "offset_all"]));
        assert_eq!(edit(&mut s, id, json!({"edge": [3000, 0]})).unwrap()["actions"], json!(["offset_edge", "add_node", "offset_all"]));
        edit(&mut s, id, json!({"node": [6000, 4000], "action": "chamfer", "to": [5000, 4000]})).unwrap();
        assert!((geom::area(&points(&s, id)).abs() - 23.5e6).abs() < 1., "{:?}", points(&s, id));
        edit(&mut s, id, json!({"edge": [3000, 0], "action": "offset_edge", "to": [3000, -1000]})).unwrap();
        assert!((geom::area(&points(&s, id)).abs() - 29.5e6).abs() < 1., "{:?}", points(&s, id));
        edit(&mut s, id, json!({"edge": [0, 2000], "action": "add_node", "to": [-500, 2000]})).unwrap();
        assert_eq!(points(&s, id).len(), 6);
    }
    let (mut s, ids) = made(r#"railing {"path": [[0,0],[3000,0],[3000,2000]]}"#, "railing");
    let id = ids[0];
    edit(&mut s, id, json!({"node": [3000, 0], "action": "move_node", "to": [4000, 0]})).unwrap();
    assert_eq!(points(&s, id), [P2(0., 0.), P2(4000., 0.), P2(3000., 2000.)]);
    edit(&mut s, id, json!({"node": [3000, 2000], "action": "remove_node"})).unwrap();
    assert_eq!(points(&s, id), [P2(0., 0.), P2(4000., 0.)], "an end goes with its segment");
}

#[test]
fn a_beam_and_a_room_separator_go_by_their_ends_and_beside_themselves() {
    let (mut s, ids) = made(r#"beam {"points": [[0,0],[5000,0]]}"#, "beam");
    let id = ids[0];
    assert_eq!(edit(&mut s, id, json!({"node": [5000, 0]})).unwrap()["actions"], json!(["move_node"]));
    edit(&mut s, id, json!({"node": [5000, 0], "action": "move_node", "to": [5000, 2000]})).unwrap();
    assert_eq!(points(&s, id), [P2(0., 0.), P2(5000., 2000.)]);
    s.execute("undo", &json!({})).unwrap();
    edit(&mut s, id, json!({"edge": [1000, 0], "action": "offset_edge", "to": [1200, 700]})).unwrap();
    assert_eq!(points(&s, id), [P2(0., 700.), P2(5000., 700.)]);
    let (mut s, ids) = made(r#"room_separator {"points": [[0,0],[3000,0]]}"#, "roomseparator");
    edit(&mut s, ids[0], json!({"node": [3000, 0], "action": "move_node", "to": [3000, 1000]})).unwrap();
    edit(&mut s, ids[0], json!({"node": [0, 0], "action": "move_node", "to": [0, 1000]})).unwrap();
    assert_eq!(points(&s, ids[0]), [P2(0., 1000.), P2(3000., 1000.)]);
}

#[test]
fn a_wall_is_taken_by_its_faces_and_corners_as_well_as_by_its_line() {
    use openarchistudio_core::contour::{Contour, Part, Takes};
    let (s, ids) = made(r#"wall {"points": [[0,0],[6000,0],[6000,4000]], "location": "centre"}"#, "wall");
    let a = *ids.iter().find(|id| s.model.wall(**id).unwrap().start == P2(0., 0.)).unwrap();
    let half = s.model.thickness(s.model.wall(a).unwrap()) / 2.;
    let c = Contour::of(&s.model, a).unwrap();
    // A face stands for the line beside it, a corner for the end it is at: the mitred one too.
    let face = c.near(P2(3000., half + 5.), 50., 20.).unwrap();
    assert_eq!((face.shown, face.part), (P2(3000., half), Part::Edge(P2(3000., 0.))));
    assert!(face.side.is_some_and(|i| c.sides()[i].takes == Takes::Edge(0)));
    for (corner, end) in [(P2(0., half), P2(0., 0.)), (P2(6000. + half, -half), P2(6000., 0.)), (P2(6000. - half, half), P2(6000., 0.))] {
        let near = c.near(corner + P2(3., 3.), 20., 20.).unwrap();
        assert_eq!((near.shown.dist(corner) < 1e-6, near.part), (true, Part::Node(end)), "{near:?}");
    }
    // The short side across its end is the end's.
    assert_eq!(c.near(P2(-5., half / 2.), 20., 20.).unwrap().part, Part::Node(P2(0., 0.)));
    assert_eq!(c.near(P2(3000., half * 6.), 20., 20.), None);
    // A round one's faces are one side each, not one for each chord.
    let (s, ids) = made(r#"wall {"points": [[0,0],[6000,0]], "arc": 120}"#, "wall");
    let c = Contour::of(&s.model, ids[0]).unwrap();
    assert_eq!(
        (c.sides().len(), c.corners().len()),
        (5, 7),
        "its line, two faces and two ends; the arc's middle, two ends and four corners"
    );
}

#[test]
fn a_contour_stands_at_each_height_of_what_it_is_of() {
    use openarchistudio_core::contour::Contour;
    let (s, ids) = made(
        r#"floor {"boundary": [[0,0],[6000,0],[6000,4000],[0,4000]]}
           wall {"points": [[0,0],[6000,0]], "height": 3000}
           beam {"points": [[0,8000],[5000,8000]]}
           text {"at": [0, 0], "text": "A"}
           detail_line {"points": [[0,0],[2000,0]]}"#,
        "floor",
    );
    let heights = |category: &str, q: P2| -> Vec<f64> {
        let (id, _) = s.model.elements.iter().find(|(_, e)| e.category() == category).unwrap();
        Contour::of(&s.model, *id).unwrap().tiers(&s.model, *id).iter().map(|t| t.at(q)[2].round()).collect()
    };
    let depth = s.model.floor_depth(floor(&s, ids[0])).round();
    assert_eq!(heights("floor", P2(0., 0.)), [-depth, 0.]);
    assert_eq!(heights("wall", P2(3000., 0.)), [0., 3000.]);
    assert_eq!(heights("beam", P2(0., 8000.)).len(), 2);
    assert!(heights("line", P2(0., 0.)).is_empty(), "a detail line is only in its view");
    // A slab's corner raised: its top is there, and so is an edit of it.
    let (mut s, ids) = made(SLAB, "floor");
    s.execute("edit_shape", &json!({"id": ids[0], "points": [{"at": [6000, 4000], "z": 500}]})).unwrap();
    let c = Contour::of(&s.model, ids[0]).unwrap();
    let top = c.tiers(&s.model, ids[0]).pop().unwrap();
    assert_eq!((top.at(P2(6000., 4000.))[2].round(), top.at(P2(0., 0.))[2].round()), (500., 0.));
    assert_eq!(top.plane(P2(6000., 4000.)).at(P2(0., 0.)).round(), 500.);
}
