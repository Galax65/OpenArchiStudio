use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::handles::*;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::view3d::P3;
use openarchistudio_core::walls;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.execute(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// A house's one storey with a level above, a wall to its top level, a column and a roof over them.
fn house() -> (Session, Id, Id, Id) {
    let mut s = Session::new();
    let ground = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Level(_))).map_or(0, |(id, _)| *id);
    let upper = run(&mut s, "level", json!({"name": "Upper", "elevation": 3000}))["id"].as_u64().unwrap_or_default();
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [8000, 0]], "level": ground, "top_level": upper}))["ids"][0]
        .as_u64()
        .unwrap_or_default();
    let column = run(&mut s, "column", json!({"at": [4000, 3000], "level": ground, "top_level": upper}))["id"].as_u64().unwrap_or_default();
    let roof = run(
        &mut s,
        "roof",
        json!({"boundary": [[-500, -500], [8500, -500], [8500, 6500], [-500, 6500]], "level": upper, "slope": 20}),
    )["id"]
        .as_u64()
        .unwrap_or_default();
    (s, wall, column, roof)
}

fn apply(s: &mut Session, id: Id, h: Handle, to: P2, z: f64) {
    let (c, p) = command(&s.model, id, h, to, z).expect("a command");
    run(s, c, p);
}

#[test]
fn a_wall_has_its_ends_and_two_arrows_and_loses_an_arrow_once_attached() {
    let (mut s, wall, _, roof) = house();
    let kinds = |s: &Session| of(&s.model, wall).iter().map(|h| h.0).collect::<Vec<_>>();
    assert_eq!(kinds(&s), [Handle::Start, Handle::End, Handle::Top, Handle::Base]);
    // Its ends at its base, on its location line, as Revit has them; and that line, drawn along its base.
    let ends: Vec<P3> = of(&s.model, wall).into_iter().filter(|h| !h.0.vertical()).map(|h| h.1).collect();
    assert_eq!(ends, [[0.0, 0.0, 0.0], [8000.0, 0.0, 0.0]]);
    assert_eq!(location_line(&s.model, wall), [[0.0, 0.0, 0.0], [8000.0, 0.0, 0.0]]);
    run(&mut s, "modify", json!({"id": wall, "attach_top": roof}));
    assert_eq!(kinds(&s), [Handle::Start, Handle::End, Handle::Base]);
}

#[test]
fn dragging_a_wall_s_arrows_changes_its_offsets_and_its_end_moves_it() {
    let (mut s, wall, ..) = house();
    let w = |s: &Session| s.model.wall(wall).cloned().unwrap_or_else(|| panic!("the wall"));
    let at = P2(0.0, 0.0);
    apply(&mut s, wall, Handle::Top, at, 3500.0);
    assert_eq!(w(&s).top_offset, 500.0);
    assert_eq!(s.model.top_z(&w(&s)), 3500.0);
    apply(&mut s, wall, Handle::Base, at, -300.0);
    assert_eq!(w(&s).base_offset, -300.0);
    assert_eq!(s.model.top_z(&w(&s)), 3500.0, "the top stays");
    apply(&mut s, wall, Handle::End, P2(9000.0, 0.0), 0.0);
    assert_eq!(w(&s).end, P2(9000.0, 0.0));
    assert_eq!(w(&s).start, P2(0.0, 0.0));
    assert!(command(&s.model, wall, Handle::Top, at, 3500.0).is_none(), "where it is already");
}

#[test]
fn an_unconnected_wall_s_base_keeps_its_top_by_its_height() {
    let mut s = Session::new();
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [8000, 0]], "height": 2500}))["ids"][0].as_u64().unwrap_or_default();
    apply(&mut s, wall, Handle::Base, P2(0.0, 0.0), 500.0);
    let w = s.model.wall(wall).cloned().unwrap_or_else(|| panic!("the wall"));
    assert_eq!((w.base_offset, w.height, s.model.top_z(&w)), (500.0, 2000.0, 2500.0));
}

#[test]
fn a_column_s_arrows_change_its_heights_and_its_place_moves_it() {
    let (mut s, _, column, _) = house();
    let span = |s: &Session| s.model.elements.get(column).map_or((0.0, 0.0), |e| s.model.column_span(e));
    assert_eq!(span(&s), (0.0, 3000.0));
    let grips = of(&s.model, column);
    assert_ne!(
        grips.iter().find(|(h, _)| *h == Handle::Place).map(|(_, q)| q),
        grips.iter().find(|(h, _)| *h == Handle::Base).map(|(_, q)| q)
    );
    apply(&mut s, column, Handle::Top, P2(0.0, 0.0), 3400.0);
    assert_eq!(span(&s), (0.0, 3400.0), "a top offset over its top level");
    apply(&mut s, column, Handle::Base, P2(0.0, 0.0), 200.0);
    assert_eq!(span(&s), (200.0, 3400.0));
    apply(&mut s, column, Handle::Place, P2(1000.0, 1000.0), 0.0);
    let at = s.model.elements.get(column).and_then(Element::column).map(|c| c.at);
    assert_eq!(at, Some(P2(1000.0, 1000.0)));
}

#[test]
fn a_column_attached_under_a_sloping_roof_follows_it_and_comes_loose_when_it_goes() {
    let (mut s, _, column, roof) = house();
    run(&mut s, "modify", json!({"id": column, "attach_top": roof}));
    let e = s.model.elements.get(column).cloned().unwrap_or_else(|| panic!("the column"));
    let (_, top) = s.model.column_span(&e);
    assert!(top > 3000.0, "under the roof's slope, above its eaves: {top}");
    let prisms = walls::column_prisms(&s.model, &e);
    assert!(!prisms.is_empty());
    let under = |q: P2| walls::underside(&s.model, s.model.elements.id(s.model.guid(roof)).unwrap_or_default(), q);
    for p in &prisms {
        for q in &p.ring {
            let expected = under(*q).unwrap_or_else(|| panic!("the roof is over {q:?}"));
            assert!((p.top.at(*q) - expected).abs() < 1e-6, "{q:?}: {} under {expected}", p.top.at(*q));
        }
    }
    // Its top moves with what it follows, and is its own again when that goes.
    run(&mut s, "delete", json!({"ids": [roof]}));
    let e = s.model.elements.get(column).cloned().unwrap_or_else(|| panic!("the column"));
    assert_eq!(e.column().and_then(|c| c.attach_top), None);
    assert_eq!(s.model.column_span(&e), (0.0, 3000.0));
}

#[test]
fn a_column_attaches_only_to_a_roof_or_a_floor_and_a_footing_never() {
    let (mut s, wall, column, roof) = house();
    assert!(s.execute("modify", &json!({"id": column, "attach_top": wall})).is_err());
    let footing = run(&mut s, "footing", json!({"at": [100, 100]}))["id"].as_u64().unwrap_or_default();
    assert!(s.execute("modify", &json!({"id": footing, "attach_top": roof})).is_err());
    assert!(s.execute("modify", &json!({"id": column, "attach_top": roof})).is_ok());
}

/// What FORMAT 20 holds of a column: its top offset and what it's attached to are in the file, by GUID, and a copy follows the
/// same roof.
#[test]
fn an_attached_column_keeps_what_it_follows_through_a_file_and_a_copy() {
    let (mut s, _, column, roof) = house();
    run(&mut s, "modify", json!({"id": column, "attach_top": roof, "top_offset": 150}));
    let held = |m: &openarchistudio_core::model::Model, id: Id| {
        m.elements.get(id).and_then(Element::column).map(|c| (c.top_offset, c.attach_top, c.attach_base))
    };
    let text = serde_json::to_string(&*s.model).unwrap_or_default();
    let (read, left_out) = openarchistudio_core::model::Model::read(&text).unwrap_or_else(|e| panic!("{e}"));
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(held(&read, column), held(&s.model, column));
    assert_eq!(held(&read, column).map(|h| (h.0, h.1.is_some())), Some((150.0, true)));
    run(&mut s, "copy", json!({"ids": [column], "by": [500, 0]}));
    let made: Vec<Id> = s.model.elements.iter().filter(|(id, e)| **id != column && e.column().is_some()).map(|(id, _)| *id).collect();
    assert_eq!(made.len(), 1);
    assert_eq!(held(&s.model, made[0]), held(&s.model, column), "the copy stands under the same roof");
}

#[test]
fn a_shell_s_ends_stretch_it_and_the_end_of_its_turn_turns_it() {
    let mut s = Session::new();
    let hole = json!([{"path": {"points": [[1000, 2000], [2000, 2000], [2000, 3000], [1000, 3000]]}}]);
    let p = json!({"profile": {"points": [[0, 0], [4000, 0]]}, "sweep": {"kind": "extruded", "along": [0, 5000, 0]}, "angle": 90, "holes": hole});
    let id = run(&mut s, "shell", p)["id"].as_u64().unwrap_or_default();
    let shell = |s: &Session, id: Id| match s.model.elements.get(id) {
        Some(Element::Shell(x)) => x.clone(),
        _ => panic!("the shell"),
    };
    let near = |a: P3, b: P3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    let ends = of(&s.model, id);
    assert!(ends.len() == 2 && near(ends[0].1, [0.0, 2000.0, 0.0]) && near(ends[1].1, [-5000.0, 2000.0, 0.0]), "{ends:?}");
    assert!(arrow(&s.model, id, Handle::Face(1)).is_some_and(|a| near(a, [-1.0, 0.0, 0.0])));
    assert!(!preview(&s.model, id, Handle::Face(1), P2(-6000.0, 0.0), 0.0).is_empty());
    apply(&mut s, id, Handle::Face(1), P2(-6000.0, 777.0), 0.0);
    assert_eq!(shell(&s, id).sweep, openarchistudio_core::shells::Sweep::Extruded { along: [0.0, 6000.0, 0.0] });
    let of_hole = |s: &Session| {
        let (x, m) = (shell(s, id), &s.model);
        x.outlines(m).get(1).map(|h| h.iter().map(|p| (p.0.round() as i64, p.1.round() as i64)).collect::<std::collections::BTreeSet<_>>())
    };
    let hole = of_hole(&s);
    apply(&mut s, id, Handle::Face(0), P2(-1000.0, 0.0), 0.0);
    assert!(shell(&s, id).at.dist(P2(-1000.0, 0.0)) < 1e-6 && of_hole(&s) == hole, "its start comes in, its hole stays: {hole:?}");
    assert!(command(&s.model, id, Handle::Face(0), P2(-9000.0, 0.0), 0.0).is_none(), "never past its other end");
    let p = json!({"profile": {"points": [[1000, 0], [1000, 2000]]}, "sweep": {"kind": "revolved", "turn": 90}, "flip": true});
    let id = run(&mut s, "shell", p)["id"].as_u64().unwrap_or_default();
    apply(&mut s, id, Handle::End, P2(-500.0, 0.0), 0.0);
    assert_eq!(shell(&s, id).sweep, openarchistudio_core::shells::Sweep::Revolved { turn: 180.0 });
}

#[test]
fn a_dragged_height_lands_on_a_level_within_reach() {
    let (s, ..) = house();
    assert_eq!(settled(&s.model, 2990.0, 20.0), 3000.0);
    assert_eq!(settled(&s.model, 2900.0, 20.0), 2900.0);
}

#[test]
fn elevation_grips_translate_a_perforated_floor_and_both_ends_of_a_sloping_beam() {
    let mut s = Session::new();
    let floor = run(
        &mut s,
        "floor",
        json!({"boundary":[[0,0],[6000,0],[6000,5000],[0,5000]],"offset":100,
        "openings":[[[2000,2000],[2000,3000],[4000,3000],[4000,2000]]]}),
    )["id"]
        .as_u64()
        .unwrap_or_default();
    let raised = |s: &Session, id| of(&s.model, id).into_iter().find(|(h, _)| *h == Handle::Top).expect("elevation arrow").1;
    let q = raised(&s, floor);
    assert!(q[0] < 2000. || q[0] > 4000. || q[1] < 2000. || q[1] > 3000.);
    let at = P2(q[0], q[1]);
    let target = q[2] + 250.;
    let rings = preview(&s.model, floor, Handle::Top, at, target);
    assert_eq!(rings.len(), 2);
    assert!(rings.iter().flatten().all(|p| (p[2] - target).abs() < 1e-6));
    let depth = s.undo_len();
    apply(&mut s, floor, Handle::Top, at, target);
    assert_eq!(raised(&s, floor)[2], target);
    assert_eq!(s.undo_len(), depth + 1);
    run(&mut s, "undo", json!({}));
    assert_eq!(raised(&s, floor), q);
    let beam =
        run(&mut s, "beam", json!({"points":[[0,500],[6000,500]],"offset":3000,"end_offset":3300}))["ids"][0].as_u64().unwrap_or_default();
    let z = raised(&s, beam)[2];
    let depth = s.undo_len();
    apply(&mut s, beam, Handle::Top, at, z - 150.);
    assert_eq!(s.undo_len(), depth + 1);
    let r = s.model.run_of(beam).expect("beam");
    assert_eq!((r.offset, r.end_offset), (2850., Some(3150.)));
    apply(&mut s, beam, Handle::Start, P2(500., 500.), 0.);
    let r = s.model.run_of(beam).expect("beam");
    assert_eq!((r.start, r.end), (P2(500., 500.), P2(6000., 500.)));
}
