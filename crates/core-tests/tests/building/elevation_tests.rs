use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn id(v: &Value) -> Id {
    v["id"].as_u64().unwrap()
}

fn a_wall(s: &mut Session, p: Value) -> Id {
    run(s, "wall", p)["ids"][0].as_u64().unwrap()
}

/// Where the elevation's mark stands (the middle of its line) and the way it looks, to the millimetre.
fn mark(s: &Session, e: Id) -> ((i64, i64), (i64, i64)) {
    let v = s.model.section(e).unwrap();
    let (mid, l) = ((v.start + v.end) * 0.5, v.looking());
    ((mid.0.round() as i64, mid.1.round() as i64), (l.0.round() as i64, l.1.round() as i64))
}

fn reference(s: &Session, e: Id) -> Value {
    serde_json::to_value(s.model.elements.get(e).unwrap()).unwrap()["reference"].clone()
}

#[test]
fn an_elevation_on_a_wall_looks_square_at_it_from_the_side_clicked() {
    let mut s = Session::new();
    // A wall running north-east, at 45°.
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [6000, 6000]]}));
    // Clicked on the wall, a little to its south-east: the mark stands out from it on that side, looking back.
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [3050, 2950]})));
    let v = s.model.section(e).unwrap().clone();
    let (mid, look) = ((v.start + v.end) * 0.5, v.looking());
    let north_west = P2(-1.0, 1.0).unit();
    assert!((look - north_west).length() < 1e-6, "{look:?}");
    assert!(((mid - P2(3000.0, 3000.0)).dot(north_west) + 1500.0).abs() < 1e-3, "1.5 m out from the centre line: {mid:?}");
    assert!((mid - P2(3000.0, 3000.0)).dot(P2(1.0, 1.0).unit()).abs() < 1e-3, "opposite where it was clicked: {mid:?}");
    // Its line reaches a metre past the wall's ends.
    assert!((v.start.dist(v.end) - (P2(6000.0, 6000.0).length() + 2000.0)).abs() < 1.0, "{v:?}");
    // The wall's centre line is kept as a line, not the wall.
    assert_eq!(reference(&s, e), json!([[0.0, 0.0], [6000.0, 6000.0]]));
    assert!(matches!(s.model.elements.get(e), Some(Element::Elevation(_))));
}

#[test]
fn an_elevation_takes_what_it_looks_at_by_its_guid_as_by_its_id() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let guid = serde_json::to_value(s.model.guid(wall)).unwrap();
    assert!(guid.is_string(), "{guid}");
    let by_id = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    let by_guid = id(&run(&mut s, "elevation", json!({"on": guid, "at": [4000, -2000]})));
    assert_eq!((reference(&s, by_guid), mark(&s, by_guid)), (reference(&s, by_id), mark(&s, by_id)));
    let err = s.execute("elevation", &json!({"on": "no such thing", "at": [0, 0]})).unwrap_err();
    assert!(err.contains("`on`"), "{err}");
    let err = s.execute("elevation", &json!({"on": "00000000-0000-4000-8000-000000000000", "at": [0, 0]})).unwrap_err();
    assert!(err.contains("00000000-0000-4000-8000-000000000000"), "{err}");
}

#[test]
fn an_elevation_stands_where_it_is_asked_when_that_is_off_the_reference() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [2000, -4000]})));
    assert_eq!(mark(&s, e), ((2000, -4000), (0, 1)));
    // From its mark its line covers the whole wall and a metre more: 6 m to the far end, 7 m each way.
    assert_eq!(s.model.section(e).unwrap().start.dist(s.model.section(e).unwrap().end).round(), 14000.0);
}

#[test]
fn an_elevation_moved_across_its_reference_turns_round_to_look_at_it() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    assert_eq!(mark(&s, e), ((4000, -2000), (0, 1)));
    let length = s.model.section(e).unwrap().start.dist(s.model.section(e).unwrap().end);
    // Along the wall it looks the same way.
    run(&mut s, "move", json!({"ids": [e], "by": [1000, 500]}));
    assert_eq!(mark(&s, e), ((5000, -1500), (0, 1)));
    // To the wall's other side: it flips, and is as long as it was.
    run(&mut s, "move", json!({"ids": [e], "by": [0, 4000]}));
    assert_eq!(mark(&s, e), ((5000, 2500), (0, -1)));
    assert!((s.model.section(e).unwrap().start.dist(s.model.section(e).unwrap().end) - length).abs() < 1e-3);
    // Past the wall's end it still looks at the wall's line.
    run(&mut s, "move", json!({"ids": [e], "by": [9000, 0]}));
    assert_eq!(mark(&s, e), ((14000, 2500), (0, -1)));
    // Turned, it turns back.
    run(&mut s, "rotate", json!({"ids": [e], "about": [14000, 2500], "angle": 30}));
    assert_eq!(mark(&s, e), ((14000, 2500), (0, -1)));
    s.execute("undo", &json!({})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(mark(&s, e), ((5000, 2500), (0, -1)));
}

#[test]
fn the_reference_is_a_line_taken_once_not_a_tie_to_the_wall() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    // The wall goes away, and the elevation stays as it is.
    run(&mut s, "move", json!({"ids": [wall], "by": [0, -5000]}));
    assert_eq!(mark(&s, e), ((4000, -2000), (0, 1)));
    run(&mut s, "delete", json!({"ids": [wall]}));
    assert_eq!(mark(&s, e), ((4000, -2000), (0, 1)));
    assert_eq!(reference(&s, e), json!([[0.0, 0.0], [8000.0, 0.0]]));
    // Moved with what it looks at, its reference goes too: it doesn't flip for being carried.
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    run(&mut s, "move", json!({"ids": [wall, e], "by": [0, 5000]}));
    assert_eq!(mark(&s, e), ((4000, 3000), (0, 1)));
    assert_eq!(reference(&s, e), json!([[0.0, 5000.0], [8000.0, 5000.0]]));
    // It is written and read back.
    let again = openarchistudio_core::model::Model::read(&s.model.to_json().unwrap()).unwrap().0;
    assert_eq!(again.section(e), s.model.section(e));
}

#[test]
fn a_line_a_slab_edge_and_a_given_line_are_references_too() {
    let mut s = Session::new();
    let floor = id(&run(&mut s, "floor", json!({"boundary": [[0, 0], [6000, 0], [6000, 4000], [0, 4000]]})));
    // The east edge, clicked just outside it.
    let e = id(&run(&mut s, "elevation", json!({"on": floor, "at": [6040, 1000]})));
    assert_eq!(mark(&s, e), ((7500, 1000), (-1, 0)));
    assert_eq!(reference(&s, e), json!([[6000.0, 0.0], [6000.0, 4000.0]]));
    let line = id(&run(&mut s, "detail_line", json!({"points": [[0, 9000], [5000, 9000]]})));
    let e = id(&run(&mut s, "elevation", json!({"on": line, "at": [2500, 8990]})));
    assert_eq!(mark(&s, e), ((2500, 7500), (0, 1)));
    // A line given outright, with a name.
    let made = run(&mut s, "elevation", json!({"reference": [[0, 0], [0, 4000]], "at": [-3000, 2000], "name": "West wing"}));
    assert_eq!(made["name"], json!("West wing"));
    assert_eq!(mark(&s, id(&made)), ((-3000, 2000), (1, 0)));
}

#[test]
fn a_wall_of_a_link_is_looked_at_as_the_projects_own() {
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0]]}));
    let path = std::env::temp_dir().join(format!("openarchistudio-elevation-link-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "at": [1000, 2000]}));
    let _ = std::fs::remove_file(&path);
    let seen = s.seen();
    let wall = seen.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).unwrap();
    assert!(openarchistudio_core::link::is_linked(wall));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [5000, 2050]})));
    assert_eq!(mark(&s, e), ((5000, 3500), (0, -1)));
    assert_eq!(reference(&s, e), json!([[1000.0, 2000.0], [9000.0, 2000.0]]));
    // A link's element by its GUID, as by the id its view gives it.
    let guid = serde_json::to_value(seen.guid(wall)).unwrap();
    let by_guid = id(&run(&mut s, "elevation", json!({"on": guid, "at": [5000, 2050]})));
    assert_eq!(reference(&s, by_guid), reference(&s, e));
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn what_cannot_be_looked_at_says_so() {
    let mut s = Session::new();
    let arc = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]], "arc": 90}));
    let err = s.execute("elevation", &json!({"on": arc, "at": [4000, 100]})).unwrap_err();
    assert!(err.contains("straight"), "{err}");
    let err = s.execute("elevation", &json!({"on": 123456, "at": [0, 0]})).unwrap_err();
    assert!(err.contains("123456"), "{err}");
    let err = s.execute("elevation", &json!({"on": arc})).unwrap_err();
    assert!(err.contains("`at`"), "{err}");
    let err = s.execute("elevation", &json!({"reference": [[0, 0], [0, 0]], "at": [5, 5]})).unwrap_err();
    assert!(err.contains("reference"), "{err}");
    let err = s.execute("elevation", &json!({"reference": [[0, 0], [1e300, 0]], "at": [5, 5]})).unwrap_err();
    assert!(err.contains("reference"), "{err}");
}

#[test]
fn an_elevations_mark_moves_apart_from_its_line_and_turns_it_round_past_the_reference() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    let line = |s: &Session| {
        let v = s.model.section(e).unwrap();
        (v.start, v.end)
    };
    let was = line(&s);
    // The mark alone, on its side of the wall: the line stays.
    run(&mut s, "move", json!({"ids": [e], "by": [3000, -1000], "end": "mark"}));
    assert_eq!(line(&s), was);
    assert_eq!(s.model.section(e).unwrap().mark, Some(P2(7000.0, -3000.0)));
    assert_eq!(s.model.section(e).unwrap().looking(), P2(0.0, 1.0));
    // Past the wall: it looks back at it, and its line comes over, as far from the wall as it was.
    run(&mut s, "move", json!({"ids": [e], "by": [0, 4000], "end": "mark"}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!((v.mark, v.looking()), (Some(P2(7000.0, 1000.0)), P2(0.0, -1.0)));
    assert_eq!((v.start, v.end), (P2(was.1.0, 2000.0), P2(was.0.0, 2000.0)));
    // Moved whole, mark and line go together and it looks the same way.
    run(&mut s, "move", json!({"ids": [e], "by": [0, 500]}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!((v.mark, v.start.1, v.looking()), (Some(P2(7000.0, 1500.0)), 2500.0, P2(0.0, -1.0)));
    // Whole across the wall: it turns round where it stands.
    run(&mut s, "move", json!({"ids": [e], "by": [0, -5000]}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!((v.mark, v.start.1, v.end.1, v.looking()), (Some(P2(7000.0, -3500.0)), -2500.0, -2500.0, P2(0.0, 1.0)));
    // A section has no mark of its own.
    let cut = id(&run(&mut s, "section", json!({"start": [0, -1000], "end": [0, 1000]})));
    let err = s.execute("move", &json!({"ids": [cut], "by": [1, 1], "end": "mark"})).unwrap_err();
    assert!(err.contains("no mark"), "{err}");
}

#[test]
fn a_views_line_moves_the_way_it_looks_and_stretches_only_when_cropped() {
    let mut s = Session::new();
    let wall = a_wall(&mut s, json!({"points": [[0, 0], [8000, 0]]}));
    let e = id(&run(&mut s, "elevation", json!({"on": wall, "at": [4000, -2000]})));
    // The line moves square to itself, whatever the drag; the mark stays.
    run(&mut s, "move", json!({"ids": [e], "by": [700, -1000], "end": "line"}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!((v.start, v.end, v.mark), (P2(-1000.0, -3000.0), P2(9000.0, -3000.0), Some(P2(4000.0, -2000.0))));
    // Uncropped, it has no grips and its ends stay.
    assert!(openarchistudio_core::elevation::grips(&v).is_empty());
    let err = s.execute("move", &json!({"ids": [e], "by": [500, 0], "end": "start"})).unwrap_err();
    assert!(err.contains("cropped"), "{err}");
    // Cropped, a grip at each end, moved along the line only.
    run(&mut s, "crop", json!({"view": e, "region": [[0, -500], [10000, 4000]]}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!(
        openarchistudio_core::elevation::grips(&v),
        vec![(openarchistudio_core::elevation::Part::Start, v.start), (openarchistudio_core::elevation::Part::End, v.end)]
    );
    run(&mut s, "move", json!({"ids": [e], "by": [1500, 900], "end": "start"}));
    run(&mut s, "move", json!({"ids": [e], "by": [-2000, 0], "end": "end"}));
    let v = s.model.section(e).unwrap().clone();
    assert_eq!((v.start, v.end, v.mark), (P2(500.0, -3000.0), P2(7000.0, -3000.0), Some(P2(4000.0, -2000.0))));
    let err = s.execute("move", &json!({"ids": [e], "by": [6450, 0], "end": "start"})).unwrap_err();
    assert!(err.contains("at least"), "{err}");
}

#[test]
fn a_far_clip_is_a_line_past_the_views_own_with_a_grip_that_sets_its_depth() {
    let mut s = Session::new();
    let cut = id(&run(&mut s, "section", json!({"start": [0, 0], "end": [6000, 0]})));
    assert_eq!(openarchistudio_core::elevation::far(s.model.section(cut).unwrap()), None);
    assert_eq!(openarchistudio_core::elevation::near(s.model.section(cut).unwrap()), None);
    let err = s.execute("move", &json!({"ids": [cut], "by": [0, 500], "end": "far"})).unwrap_err();
    assert!(err.contains("far clip"), "{err}");
    run(&mut s, "modify", json!({"id": cut, "near": 500, "depth": 3000}));
    let v = s.model.section(cut).unwrap().clone();
    assert_eq!(openarchistudio_core::elevation::far(&v), Some((P2(0.0, 3000.0), P2(6000.0, 3000.0))));
    assert_eq!(
        openarchistudio_core::elevation::near(&v),
        Some((P2(0.0, 500.0), P2(6000.0, 500.0))),
        "the band starts 500 mm past the line"
    );
    assert_eq!(openarchistudio_core::elevation::grips(&v), vec![(openarchistudio_core::elevation::Part::Far, P2(3000.0, 3000.0))]);
    run(&mut s, "move", json!({"ids": [cut], "by": [250, 1500], "end": "far"}));
    assert_eq!(s.model.section(cut).unwrap().depth, Some(4500.0));
    let err = s.execute("move", &json!({"ids": [cut], "by": [0, -4500], "end": "far"})).unwrap_err();
    assert!(err.contains("at least"), "{err}");
    // A section's start, cropped: what is noted in the view stays over the model.
    run(&mut s, "crop", json!({"view": cut, "region": [[0, 0], [6000, 3000]]}));
    let note = id(&run(&mut s, "text", json!({"view": cut, "at": [2000, 1000], "text": "here"})));
    run(&mut s, "move", json!({"ids": [cut], "by": [500, 0], "end": "start"}));
    let Some(Element::Text(n)) = s.model.elements.get(note) else { panic!("no note") };
    assert_eq!(n.at, P2(1500.0, 1000.0));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.section(cut).unwrap().start, P2(0.0, 0.0));
}
