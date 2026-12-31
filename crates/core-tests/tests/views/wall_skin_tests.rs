//! A plan's wall layers where walls meet, by their building materials' priorities (`walls/run_on.rs`).

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::ids::Id;
use openarchistudio_core::render::*;
use openarchistudio_core::walls::run_on::{Skins, skins};
use serde_json::json;

/// Plaster 15, block 200, insulation 80, plaster 15; and a partition of plaster 15, block 80, plaster 15.
fn project(block: u16, partition: u16) -> Session {
    let mut s = Session::new();
    for (name, priority) in [("Plaster", 100), ("Block", block), ("Wool", 200), ("Partition block", partition)] {
        s.execute("material", &json!({"name": name, "building": {"priority": priority}})).unwrap();
    }
    let layer = |f: &str, m: &str, t: f64| json!({"function": f, "material": m, "thickness": t});
    let outer = [
        layer("finish", "Plaster", 15.0),
        layer("structure", "Block", 200.0),
        layer("thermal", "Wool", 80.0),
        layer("finish", "Plaster", 15.0),
    ];
    let inner = [layer("finish", "Plaster", 15.0), layer("structure", "Partition block", 80.0), layer("finish", "Plaster", 15.0)];
    for (name, layers) in [("Outer", &outer[..]), ("Inner", &inner[..])] {
        s.execute("type", &json!({"category": "wall", "name": name, "layers": layers})).unwrap();
    }
    s
}

fn wall(s: &mut Session, kind: &str, a: [f64; 2], b: [f64; 2]) -> Id {
    let made = s.execute("wall", &json!({"points": [a, b], "type": kind, "location": "center"})).unwrap();
    made["ids"][0].as_u64().unwrap() as Id
}

fn cut(s: &Session, id: Id) -> Option<Skins> {
    skins(&s.model, id, None, 1200.0, &|_| true)
}

/// The layers of `skins` at a point.
fn at(skins: &Skins, p: P2) -> Vec<usize> {
    skins.rings.iter().filter(|(_, r)| geom::contains(r, p)).map(|(k, _)| *k).collect()
}

fn level(s: &Session) -> Id {
    s.model.levels()[0].0
}

/// A host along x, its wool to the south, and a partition that comes to it from there.
fn tee(block: u16, partition: u16) -> (Session, Id, Id) {
    let mut s = project(block, partition);
    let host = wall(&mut s, "Outer", [0.0, 0.0], [6000.0, 0.0]);
    let stem = wall(&mut s, "Inner", [3000.0, -3000.0], [3000.0, 0.0]);
    (s, host, stem)
}

#[test]
fn a_stronger_core_runs_through_plaster_and_insulation_to_the_core() {
    let (s, host, stem) = tee(700, 600);
    let (h, t) = (cut(&s, host).unwrap(), cut(&s, stem).unwrap());
    // The host's faces are at 155 and -155: plaster to -140, wool to -60, block to 140.
    for y in [-150.0, -100.0, -65.0] {
        assert_eq!((at(&t, P2(3000.0, y)), at(&h, P2(3000.0, y))), (vec![1], vec![]), "{y}");
        assert_eq!(at(&h, P2(3300.0, y)).len(), 1, "beside it the host is whole, {y}");
    }
    assert_eq!((at(&t, P2(3000.0, -50.0)), at(&h, P2(3000.0, -50.0))), (vec![], vec![1]), "it stops at the stronger core");
    // Its plaster stops at the host's face: an equal gives way to nothing.
    assert_eq!((at(&t, P2(2952.0, -150.0)), at(&h, P2(2952.0, -150.0))), (vec![], vec![3]));
    // Nowhere do two layers lie over each other.
    for x in (2900..3100).step_by(7) {
        for y in (-300..200).step_by(7) {
            let p = P2(f64::from(x) + 0.3, f64::from(y) + 0.3);
            assert!(at(&h, p).len() + at(&t, p).len() <= 1, "{p:?}");
        }
    }
}

#[test]
fn a_weaker_core_stops_where_the_stronger_layer_begins_and_no_core_passes_the_far_finish() {
    // Weaker than wool, stronger than plaster: only through the plaster.
    let (s, _, stem) = tee(700, 150);
    let t = cut(&s, stem).unwrap();
    assert_eq!((at(&t, P2(3000.0, -150.0)), at(&t, P2(3000.0, -100.0))), (vec![1], vec![]));
    // The strongest passes the host's core and stops at the finish behind it.
    let (s, host, stem) = tee(700, 900);
    let (h, t) = (cut(&s, host).unwrap(), cut(&s, stem).unwrap());
    assert_eq!((at(&t, P2(3000.0, 100.0)), at(&h, P2(3000.0, 100.0))), (vec![1], vec![]));
    assert_eq!((at(&t, P2(3000.0, 150.0)), at(&h, P2(3000.0, 150.0))), (vec![], vec![0]));
}

#[test]
fn walls_without_priorities_or_not_shown_keep_their_layers_whole() {
    let (mut s, host, stem) = tee(700, 600);
    assert!(skins(&s.model, host, None, 1200.0, &|id| id != stem).is_none(), "a hidden wall cuts nothing");
    s.execute("material", &json!({"name": "Partition block", "building": null})).unwrap();
    assert!(cut(&s, host).is_none() && cut(&s, stem).is_none());
}

#[test]
fn no_layer_runs_on_into_a_door() {
    let (mut s, host, stem) = tee(700, 600);
    s.execute("door", &json!({"at": [3000, 0], "type": "Single 800 x 2100"})).unwrap();
    assert!(cut(&s, host).is_none() && cut(&s, stem).is_none());
}

#[test]
fn at_a_corner_the_stronger_core_runs_on_and_the_finish_goes_round() {
    let mut s = project(700, 600);
    let a = wall(&mut s, "Outer", [0.0, 0.0], [4000.0, 0.0]);
    let b = wall(&mut s, "Inner", [0.0, 0.0], [0.0, -4000.0]);
    let (a, b) = (cut(&s, a).unwrap(), cut(&s, b).unwrap());
    // `b`'s block is between x -40 and 40: `a`'s reaches its far side.
    assert_eq!((at(&a, P2(-35.0, 0.0)), at(&b, P2(-35.0, 0.0))), (vec![1], vec![]));
    // The outer plaster is there in one of them or the other, never the core.
    for p in [P2(-50.0, 0.0), P2(-50.0, 100.0), P2(0.0, 150.0)] {
        let (x, y) = (at(&a, p), at(&b, p));
        assert_eq!(x.len() + y.len(), 1, "{p:?}");
        assert!(!x.contains(&1) && !y.contains(&1), "{p:?}");
    }
    // Two alike walls keep their mitre.
    let mut s = project(700, 600);
    let a = wall(&mut s, "Outer", [0.0, 0.0], [4000.0, 0.0]);
    wall(&mut s, "Outer", [0.0, -4000.0], [0.0, 0.0]);
    assert!(cut(&s, a).is_none());
}

#[test]
fn where_two_walls_cross_the_stronger_core_goes_through() {
    let mut s = project(700, 600);
    let a = wall(&mut s, "Outer", [0.0, 0.0], [6000.0, 0.0]);
    let b = wall(&mut s, "Inner", [3000.0, -3000.0], [3000.0, 3000.0]);
    assert!(cut(&s, a).is_some(), "the partition's core goes through its plaster and wool");
    let b = cut(&s, b).unwrap();
    assert_eq!((at(&b, P2(3000.0, 0.0)), at(&b, P2(3000.0, -100.0))), (vec![], vec![1]));
}

#[test]
fn one_material_reads_as_one_and_two_have_a_line_between_them() {
    // Whether a line runs across the partition's core where it meets the host's, at y = -60.
    let across = |s: &Session, ids: [Id; 2]| {
        ids.into_iter()
            .filter_map(|id| cut(s, id))
            .flat_map(|k| k.lines)
            .any(|l| l.windows(2).any(|e| geom::dist_to_segment(P2(3000.0, -60.0), e[0], e[1]) < 0.5))
    };
    let (s, host, stem) = tee(700, 600);
    assert!(across(&s, [host, stem]));
    let mut s = project(700, 600);
    let layers = json!([
        {"function": "finish", "material": "Plaster", "thickness": 15},
        {"function": "structure", "material": "Block", "thickness": 80},
        {"function": "finish", "material": "Plaster", "thickness": 15}
    ]);
    s.execute("type", &json!({"category": "wall", "name": "Inner", "layers": layers})).unwrap();
    let host = wall(&mut s, "Outer", [0.0, 0.0], [6000.0, 0.0]);
    let stem = wall(&mut s, "Inner", [3000.0, -3000.0], [3000.0, 0.0]);
    assert!(!across(&s, [host, stem]));
}

#[test]
fn a_plan_draws_the_join_and_draws_it_again_after_an_edit() {
    let (mut s, _, stem) = tee(700, 600);
    let view = plan_fit(&s.model, level(&s), 900, 700, false);
    let pixels = |s: &Session| rgba(&draw_near(&s.model, level(s), view), None).unwrap();
    let before = pixels(&s);
    let (_, mut kept) = draw_near_kept(&s.model, level(&s), view, false, None);
    let mut again = 0;
    // The twin in `draw_near_kept` holds each to the whole plan.
    for (command, params) in [
        ("move", json!({"ids": [stem], "by": [700, 0]})),
        ("door", json!({"at": [3700, 0], "type": "Single 800 x 2100"})),
        ("undo", json!({})),
        ("move", json!({"ids": [stem], "by": [0, -900]})),
        ("wall", json!({"points": [[1500, 0], [1500, 2000]], "type": "Inner", "location": "center"})),
    ] {
        s.execute(command, &params).unwrap();
        let (d, k) = draw_near_kept(&s.model, level(&s), view, false, Some(kept));
        assert!(rgba(&d, None).unwrap() == pixels(&s), "after {command} {params}");
        again += usize::from(k.again);
        kept = k;
    }
    assert!(again > 0);
    let (mut s, _, _) = tee(700, 600);
    assert!(before == pixels(&s));
    s.execute("material", &json!({"name": "Partition block", "building": {"priority": 50}})).unwrap();
    assert!(before != pixels(&s), "a priority changes the plan");
}
