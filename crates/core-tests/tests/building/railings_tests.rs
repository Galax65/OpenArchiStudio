use openarchistudio_core::engine::Session;
use openarchistudio_core::geom;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::PartAt;
use openarchistudio_core::model::Pattern;
use openarchistudio_core::model::PostKind;
use openarchistudio_core::model::RailingPartKind;
use openarchistudio_core::model::RailingType;
use openarchistudio_core::railings::*;
use openarchistudio_core::view3d::P3;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: serde_json::Value) -> serde_json::Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn a_type_stacks_rails_posts_between_balusters_and_panels() {
    let mut s = Session::new();
    let t = run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "Bars", "rails": [
                {"name": "Top", "shape": "circle", "width": 50, "height": 1000},
                {"name": "Rail1", "width": 40, "depth": 40, "height": 200}],
              "posts": [
                {"name": "Post", "width": 60, "spacing": 1200},
                {"name": "Bar", "kind": "baluster", "width": 15, "spacing": 120, "bottom": "Rail1", "top": "Top"}]}),
    );
    assert_eq!(s.model.types.railing["Bars"].height, 1000.0, "the top of its highest rail: {t}");
    let id = run(&mut s, "railing", json!({"path": [[0, 0], [3000, 0]], "type": "Bars"}))["ids"][0].as_u64().unwrap();
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    let pieces = parts(&s.model, rl);
    // Two rails; posts at 0, 1000, 2000 and 3000 (1200 apart at most); 8 bars in each of the 3 bays.
    assert_eq!(pieces.len(), 2 + 4 + 24);
    let round = pieces.iter().filter(|p| matches!(p.piece, Piece::Sweep { round: true, .. })).count();
    assert_eq!(round, 1, "the round top rail");
    // A bar stands on Rail1's top (200) and goes up to Top's underside (950).
    let (_, bottom, top) = pieces.last().unwrap().piece.prisms()[0].clone();
    assert_eq!((bottom.z, top.z), (200.0, 950.0));
    // A panel in each bay instead of the bars, 10 in from each post's face.
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "Bars", "posts": [{"name": "Post", "width": 60, "spacing": 1200}],
            "panel": {"thickness": 12, "bottom": 100, "top": "Top", "side_gap": 10}}),
    );
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    let pieces = parts(&s.model, rl);
    assert_eq!(pieces.len(), 2 + 4 + 3);
    let (ring, bottom, top) = pieces.last().unwrap().piece.prisms()[0].clone();
    assert_eq!((bottom.z, top.z), (100.0, 950.0));
    assert!((ring[0].0 - 2040.0).abs() < 1e-6, "from 2000 + 30 + 10: {ring:?}");
    // A post can't stand on a rail, and a baluster goes up to a rail the type has.
    let bad = json!({"category": "railing", "name": "Bars", "posts": [{"name": "B", "kind": "baluster", "width": 15, "spacing": 120, "top": "Nope"}]});
    assert!(s.execute("type", &bad).unwrap_err().contains("no rail `Nope`"));
}

#[test]
fn a_railing_over_a_stair_and_the_floor_it_comes_up_to_follows_both() {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1000}))["id"].as_u64().unwrap();
    let l = openarchistudio_core::stairs::layout(&s.model, s.model.elements.get(stair).unwrap()).unwrap();
    let &(top, z_top) = l.walk.last().unwrap();
    let (_, z_foot) = l.walk[0];
    let floor = run(
        &mut s,
        "floor",
        json!({"level": "Level 2", "boundary": [[-2000, top.1], [2000, top.1], [2000, top.1 + 3000.0], [-2000, top.1 + 3000.0]]}),
    )["id"]
        .as_u64()
        .unwrap();
    let id = run(&mut s, "railing", json!({"path": [[-450, 0], [-450, top.1 + 2000.0]]}))["ids"][0].as_u64().unwrap();
    let flat = |s: &Session| {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        openarchistudio_core::stairs::railing(&s.model, rl)
    };
    assert!(flat(&s).iter().all(|(_, z)| *z == 0.0), "on its level, without hosts");
    assert_eq!(run(&mut s, "railing_hosts", json!({"id": id, "add": [stair, floor]}))["hosts"], json!([stair, floor]));
    let line = flat(&s);
    assert!((line.first().unwrap().1 - z_foot - 3000.0 / 17.0).abs() < 1e-6, "over the first nosing, one riser up");
    let end = line.last().unwrap();
    assert_eq!(end.1, s.model.levels()[1].1.elevation, "on the floor's top");
    // At the stair's top, no lower than the floor there and at most the type's extra 100 mm over it.
    let at = |y: f64| {
        let w = line.windows(2).find(|w| (w[0].0.1 - y) * (w[1].0.1 - y) <= 0.0).unwrap();
        let k = if (w[1].0.1 - w[0].0.1).abs() > 1e-9 { (y - w[0].0.1) / (w[1].0.1 - w[0].0.1) } else { 0.0 };
        w[0].1 + (w[1].1 - w[0].1) * k
    };
    let z = at(top.1);
    assert!(z >= z_top - 1e-6 && z <= z_top + 100.0 + 1e-6, "up the stair: {z} at its top, {z_top}: {line:?}");
    // The floor goes: the railing keeps the stair, and the stair's top height past it.
    run(&mut s, "delete", json!({"ids": [floor]}));
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    assert_eq!(hosts(rl).len(), 1);
}

/// Where railing `id`'s posts stand, their middles in plan and their bottoms.
fn post_spots(s: &Session, id: u64) -> Vec<(P2, f64)> {
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    parts(&s.model, rl)
        .iter()
        .filter(|p| p.at.kind == RailingPartKind::Post)
        .map(|p| {
            let (ring, bottom, _) = p.piece.prisms()[0].clone();
            (geom::centroid(&ring), bottom.z)
        })
        .collect()
}

#[test]
fn posts_line_up_with_every_so_many_steps_counted_from_each_post_and_stand_on_the_treads() {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1200}))["id"].as_u64().unwrap();
    let typed = |s: &mut Session, post: serde_json::Value| {
        run(
            s,
            "type",
            json!({"category": "railing", "name": "Stepped", "rails": [{"name": "Top", "width": 50, "height": 900}],
                "posts": [post]}),
        );
    };
    typed(&mut s, json!({"name": "Post", "width": 40, "steps": 3, "top": "Top"}));
    let id = run(&mut s, "railing", json!({"host": stair, "side": "left", "type": "Stepped"}))["ids"][0].as_u64().unwrap();
    // 17 risers, 16 treads 280 deep. A post at the railing's start and end; between, on every third tread counted from
    // the start's: treads 3, 6, 9, 12 and 15, each in the middle of its tread and on its top.
    let each = 3000.0 / 17.0;
    let tread = |y: f64| (y / 280.0 - 0.5).round() + 1.0;
    let posts = post_spots(&s, id);
    let ys: Vec<f64> = posts.iter().map(|(c, _)| c.1.round()).collect();
    assert_eq!(ys, vec![0.0, 700.0, 1540.0, 2380.0, 3220.0, 4060.0, 4480.0], "{posts:?}");
    for (c, z) in &posts[1..6] {
        assert!((z - tread(c.1) * each).abs() < 1e-6, "on its tread's top: {z} at {}", c.1);
    }
    // With each flight's first and last step: the count starts again from the first.
    typed(&mut s, json!({"name": "Post", "width": 40, "steps": 3, "flight_ends": true, "top": "Top"}));
    let steps: Vec<f64> = post_spots(&s, id).iter().map(|(c, _)| c.1).filter(|y| *y > 1.0 && *y < 4479.0).map(tread).collect();
    assert_eq!(steps, vec![1.0, 4.0, 7.0, 10.0, 13.0, 16.0]);
    // Without the ends: every third step from the stair's foot.
    typed(&mut s, json!({"name": "Post", "width": 40, "steps": 3, "skip_ends": true, "top": "Top"}));
    let steps: Vec<f64> = post_spots(&s, id).iter().map(|(c, _)| tread(c.1)).collect();
    assert_eq!(steps, vec![3.0, 6.0, 9.0, 12.0, 15.0]);
}

/// A stair going up north six risers, a landing turning left, six more west, a landing turning right, and the rest
/// north: a Z.
fn z_stair(s: &mut Session) -> u64 {
    run(s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1200, "landings": [{"at": 6, "turn": 90}, {"at": 12, "turn": -90}]}))
            ["id"]
            .as_u64()
            .unwrap()
}

#[test]
fn on_a_z_stair_posts_stand_where_each_landing_starts_turns_and_ends_and_the_count_starts_again_after_them() {
    let mut s = Session::new();
    let stair = z_stair(&mut s);
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "Z", "rails": [{"name": "Top", "width": 50, "height": 900}],
            "posts": [{"name": "Post", "width": 40, "steps": 2, "spacing": 1000, "top": "Top"}],
            "panel": {"thickness": 10, "bottom": 100, "top": "Top"}}),
    );
    let l = openarchistudio_core::stairs::layout(&s.model, s.model.elements.get(stair).unwrap()).unwrap();
    for side in ["left", "right"] {
        let id = run(&mut s, "railing", json!({"host": stair, "side": side, "type": "Z"}))["ids"][0].as_u64().unwrap();
        let posts = post_spots(&s, id);
        // Each landing has a post on it: at its start, its corner and its end on the outer side; at its one corner
        // on the inner side, where the landing is only as long as the railing is in from the stair's edge.
        for pad in l.pads.iter().filter(|p| !p.tread) {
            let on: Vec<&(P2, f64)> = posts.iter().filter(|(c, _)| geom::contains(&pad.ring, *c)).collect();
            assert!(!on.is_empty(), "{side}: a post on the landing at {}: {posts:?}", pad.z);
            assert!(on.iter().all(|(_, z)| (*z - pad.z).abs() < 1e-6), "{side}: standing on it");
        }
        // No bay of panel is longer than three treads on a flight (the posts are on every second step after each), or
        // than the spacing on a landing.
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        let mut bays: std::collections::BTreeMap<usize, f64> = Default::default();
        for p in parts(&s.model, rl).iter().filter(|p| p.at.kind == RailingPartKind::Panel) {
            for (ring, ..) in p.piece.prisms() {
                *bays.entry(p.at.index).or_default() += ring[0].dist(ring[1]);
            }
        }
        assert!(bays.values().all(|len| *len < 1000.0), "{side}: {bays:?}");
    }
}

#[test]
fn a_curved_stair_s_railing_climbs_smoothly_over_its_nosings_and_its_posts_line_up_with_its_steps() {
    let mut s = Session::new();
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "C", "rails": [{"name": "Top", "width": 50, "height": 900}],
            "posts": [{"name": "Post", "width": 40, "steps": 3, "top": "Top"}]}),
    );
    let spiral =
        run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1000, "spiral": {"radius": 1200}}))["id"].as_u64().unwrap();
    let arc = run(&mut s, "stair", json!({"start": [8000, 0], "path": [{"to": [8000, 3000], "arc": 120}]}))["id"].as_u64().unwrap();
    for st in [spiral, arc] {
        let treads = openarchistudio_core::stairs::layout(&s.model, s.model.elements.get(st).unwrap())
            .unwrap()
            .pads
            .iter()
            .filter(|p| p.tread)
            .count();
        for side in ["left", "right"] {
            let id = run(&mut s, "railing", json!({"host": st, "side": side, "type": "C"}))["ids"][0].as_u64().unwrap();
            let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
            let line = openarchistudio_core::stairs::railing(&s.model, rl);
            // Going up all the way, never down, and with no step in it: each stretch's slope near the next one's.
            let slopes: Vec<f64> =
                line.windows(2).filter(|w| w[0].0.dist(w[1].0) > 1.0).map(|w| (w[1].1 - w[0].1) / w[0].0.dist(w[1].0)).collect();
            assert!(slopes.iter().all(|g| *g > -1e-6), "{side}: never down: {line:?}");
            let (lo, hi) = slopes.iter().fold((f64::MAX, f64::MIN), |(lo, hi), g| (lo.min(*g), hi.max(*g)));
            assert!(hi - lo < 0.05, "{side}: one slope all the way, {lo} to {hi}: {line:?}");
            // Posts on every third step, and at the ends: not one at each corner the curve is drawn in.
            let posts = post_spots(&s, id).len();
            assert!(posts <= treads / 3 + 2 && posts >= treads / 3, "{side}: {posts} posts for {treads} steps");
        }
    }
}

#[test]
fn a_part_of_a_railing_is_deleted_its_height_changed_its_ends_run_on_and_its_material_its_own() {
    let mut s = Session::new();
    run(&mut s, "material", json!({"name": "Oak", "color": [150, 100, 50]}));
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "B", "rails": [{"name": "Top", "width": 50, "height": 1000, "extend_end": 300}],
            "posts": [{"name": "Post", "width": 40, "spacing": 1000}, {"name": "Bar", "kind": "baluster", "width": 20, "spacing": 200, "top": "Top"}]}),
    );
    let id = run(&mut s, "railing", json!({"path": [[0, 0], [3000, 0]], "type": "B"}))["ids"][0].as_u64().unwrap();
    let got = |s: &Session| {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        parts(&s.model, rl)
    };
    // Its type runs the rail on 300 past its end, level.
    let rail_end = |s: &Session| {
        let all = got(s);
        let Piece::Sweep { path, .. } = &all.iter().find(|p| p.at.kind == RailingPartKind::Rail).unwrap().piece else { panic!() };
        path.last().unwrap()[0]
    };
    assert!((rail_end(&s) - 3300.0).abs() < 1e-6);
    let posts = got(&s).iter().filter(|p| p.at.kind == RailingPartKind::Post).count();
    assert_eq!(posts, 4);
    let listed = run(&mut s, "railing_part", json!({"id": id}));
    let names: Vec<String> = listed["parts"].as_array().unwrap().iter().map(|p| format!("{}/{}", p["category"], p["ifc"])).collect();
    assert!(names.contains(&"\"railingpost\"/\"IFCMEMBER.POST\"".to_string()), "{names:?}");
    run(&mut s, "railing_part", json!({"id": id, "part": {"kind": "post", "name": "Post", "index": 1}, "exclude": true}));
    assert_eq!(got(&s).iter().filter(|p| p.at.kind == RailingPartKind::Post).count(), 3, "one left out");
    run(&mut s, "railing_part", json!({"id": id, "part": {"kind": "post", "name": "Post", "index": 2}, "height": 1500, "material": "Oak"}));
    let tall = got(&s).into_iter().find(|p| p.at == PartAt { kind: RailingPartKind::Post, name: "Post".into(), index: 2 }).unwrap();
    let (_, bottom, top) = tall.piece.prisms()[0].clone();
    assert_eq!((top.z - bottom.z, tall.material.as_str()), (1500.0, "Oak"));
    run(
        &mut s,
        "railing_part",
        json!({"id": id, "part": {"kind": "rail", "name": "Top", "index": 0}, "extend_start": 200, "extend_end": 100}),
    );
    assert!((rail_end(&s) - 3400.0).abs() < 1e-6, "the railing's 100 on top of its type's 300");
    // A rail has no height of its own, and a part the railing doesn't have is named.
    let bad = s.execute("railing_part", &json!({"id": id, "part": {"kind": "rail", "name": "Top", "index": 0}, "height": 5}));
    assert!(bad.unwrap_err().contains("only a post or a baluster"));
    let none = s.execute("railing_part", &json!({"id": id, "part": {"kind": "post", "name": "Post", "index": 40}, "exclude": true}));
    assert!(none.unwrap_err().contains("has no post `Post` 40"));
    // A parameter of posts, each its own.
    run(&mut s, "parameter", json!({"name": "Finish", "kind": "text", "categories": ["railingpost"]}));
    run(
        &mut s,
        "railing_part",
        json!({"id": id, "part": {"kind": "post", "name": "Post", "index": 0}, "params": {"Finish": "Galvanised"}}),
    );
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    assert_eq!(
        rl.parts.iter().find(|e| e.at.index == 0 && e.at.kind == RailingPartKind::Post).unwrap().params["Finish"],
        json!("Galvanised")
    );
    assert!(rl.parts.iter().all(|e| e.id != 0), "each change a part with an id");
    // Put back as the type makes it.
    run(
        &mut s,
        "railing_part",
        json!({"id": id, "parts": [{"kind": "post", "name": "Post", "index": 1}, {"kind": "post", "name": "Post", "index": 2}], "reset": true}),
    );
    assert_eq!(got(&s).iter().filter(|p| p.at.kind == RailingPartKind::Post).count(), 4);
    // In IFC: the railing made of its parts, each of its own class.
    let file = openarchistudio_core::ifc::export(&s.model);
    for class in ["IFCRAILING(", "IFCMEMBER(", ".POST.", "'BALUSTER'", ".HANDRAIL."] {
        assert!(file.contains(class), "{class}");
    }
}

#[test]
fn a_railing_follows_a_sloped_floor_and_a_shaped_one() {
    let mut s = Session::new();
    let floor = run(
        &mut s,
        "floor",
        json!({"boundary": [[0, 0], [6000, 0], [6000, 3000], [0, 3000]],
            "slope": 5, "arrow": [[0, 1500], [6000, 1500]]}),
    )["id"]
        .as_u64()
        .unwrap();
    let id = run(&mut s, "railing", json!({"path": [[0, 100], [6000, 100]], "hosts": [floor]}))["ids"][0].as_u64().unwrap();
    let line = |s: &Session| {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        openarchistudio_core::stairs::railing(&s.model, rl)
    };
    let end = line(&s).last().unwrap().1;
    assert!((end - 6000.0 * 5f64.to_radians().tan()).abs() < 1.0, "up the slope: {end}");
    // A point raised in the middle of a flat floor: the railing goes over it, up and down.
    run(&mut s, "modify", json!({"id": floor, "slope": 0, "arrow": null}));
    run(&mut s, "add_point", json!({"id": floor, "at": [3000, 100], "z": 300}));
    let z: Vec<f64> = line(&s).iter().map(|(_, z)| *z).collect();
    let high = z.iter().copied().fold(f64::MIN, f64::max);
    // Straight up to it and down: never under the floor, at most 100 mm over it (the type's extra).
    assert!((300.0..=400.0).contains(&high) && z[0].abs() < 1.0 && z.last().unwrap().abs() < 1.0, "{z:?}");
}

#[test]
fn a_gooseneck_goes_level_to_the_flight_then_straight_up() {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1000, "landings": [{"at": 8, "turn": -90}]}))["id"]
        .as_u64()
        .unwrap();
    let id = run(&mut s, "railing", json!({"host": stair, "side": "left"}))["ids"][0].as_u64().unwrap();
    let line = |s: &Session| {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        openarchistudio_core::stairs::railing(&s.model, rl)
    };
    let upright = |l: &[(P2, f64)]| l.windows(2).any(|w| w[0].0.dist(w[1].0) <= 1.0 + 1e-9 && (w[1].1 - w[0].1) > 100.0);
    assert!(!upright(&line(&s)), "climbing on a slope, by default");
    let name = "Railing - 1000mm";
    run(&mut s, "type", json!({"category": "railing", "name": name, "transition": "gooseneck"}));
    let l = line(&s);
    assert!(upright(&l), "straight up where the next flight starts: {l:?}");
}

#[test]
fn balusters_stand_from_the_start_round_the_middle_or_alone_and_a_railing_flips() {
    let mut s = Session::new();
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "B", "rails": [{"name": "Top", "width": 50, "height": 1000, "offset": 100}],
            "posts": [{"name": "Post", "width": 40, "spacing": 1000},
                      {"name": "Bar", "kind": "baluster", "width": 20, "spacing": 300, "justify": "start", "shift": 50, "top": "Top"}]}),
    );
    let id = run(&mut s, "railing", json!({"path": [[0, 0], [1000, 0]], "type": "B"}))["ids"][0].as_u64().unwrap();
    let bars = |s: &Session| -> Vec<f64> {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        parts(&s.model, rl)
            .iter()
            .filter(|p| p.which == Which::Post(1))
            .map(|p| (geom::centroid(&p.piece.prisms()[0].0).0 * 1000.0).round() / 1000.0)
            .collect()
    };
    // Clear of the posts (20 + 10 in from each end), from the start, 50 on, 300 apart.
    assert_eq!(bars(&s), vec![80.0, 380.0, 680.0]);
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "B", "posts": [{"name": "Post", "width": 40, "spacing": 1000},
            {"name": "Bar", "kind": "baluster", "width": 20, "spacing": 300, "justify": "centre", "top": "Top"}]}),
    );
    assert_eq!(bars(&s), vec![200.0, 500.0, 800.0]);
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "B", "posts": [{"name": "Post", "width": 40, "spacing": 1000},
            {"name": "Bar", "kind": "baluster", "width": 20, "single": true, "justify": "end", "shift": 100, "top": "Top"}]}),
    );
    assert_eq!(bars(&s), vec![870.0]);
    // Flipped, the rail 100 to the left goes 100 to the right.
    let rail_y = |s: &Session| {
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        let Piece::Sweep { path, .. } = &parts(&s.model, rl)[0].piece else { panic!() };
        path[0][1]
    };
    assert_eq!(rail_y(&s), 100.0);
    run(&mut s, "modify", json!({"id": id, "flip": true}));
    assert_eq!(rail_y(&s), -100.0);
    // One kind of post only.
    let two = json!({"category": "railing", "name": "B", "posts": [{"name": "A", "width": 40}, {"name": "C", "width": 40}]});
    assert!(s.execute("type", &two).unwrap_err().contains("more than one kind of post"));
}

#[test]
fn rails_apart_end_at_a_step_the_higher_running_on() {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1000, "landings": [{"at": 8, "turn": -90}]}))["id"]
        .as_u64()
        .unwrap();
    let name = "Railing - 1000mm";
    run(&mut s, "type", json!({"category": "railing", "name": name, "transition": "separate"}));
    let id = run(&mut s, "railing", json!({"host": stair, "side": "left"}))["ids"][0].as_u64().unwrap();
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    let rails = parts(&s.model, rl).iter().filter(|p| p.which == Which::Rail(0)).count();
    assert_eq!(rails, 2, "the landing's rail and the flight's, apart");
}

/// A straight stair with a landing half way, and its left railing's line: each point's distance up the stair (y)
/// and height; the landing's two ends, its height, a riser and a going.
/// The line up the stair (y, height), the landing's ends, its height, a riser and a going.
type Landing = (Vec<(f64, f64)>, (f64, f64), f64, f64, f64);

fn landing_line(transition: &str) -> Landing {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1200, "landings": [{"at": 8, "turn": 0}]}))["id"]
        .as_u64()
        .unwrap();
    let name = "Railing - 1000mm";
    run(&mut s, "type", json!({"category": "railing", "name": name, "transition": transition}));
    let id = run(&mut s, "railing", json!({"host": stair, "side": "left"}))["ids"][0].as_u64().unwrap();
    let l = openarchistudio_core::stairs::layout(&s.model, s.model.elements.get(stair).unwrap()).unwrap();
    let (a, b) = (&l.runs[0], &l.runs[1]);
    let each = (a.z.1 - a.z.0) / f64::from(a.risers);
    let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
    let line = openarchistudio_core::stairs::railing(&s.model, rl).into_iter().map(|(p, z)| (p.1, z)).collect();
    (line, (a.end().1, b.start.1), a.z.1, each, a.going())
}

/// The line's height `y` up the stair.
fn height_at(line: &[(f64, f64)], y: f64) -> f64 {
    let w = line.windows(2).find(|w| w[0].0 <= y + 1e-9 && w[1].0 >= y - 1e-9).unwrap();
    if w[1].0 - w[0].0 > 1e-9 { w[0].1 + (w[1].1 - w[0].1) * (y - w[0].0) / (w[1].0 - w[0].0) } else { w[1].1 }
}

#[test]
fn over_a_landing_the_line_is_level_and_the_next_flight_runs_on_over_it() {
    let (line, (from, to), landing, each, going) = landing_line("continuous");
    // The line is the top of what the rails stand over: the landing's top, the nosings.
    let h = 0.0;
    // Level over the landing from where the flight below arrives, up to a going before the next flight.
    for y in [from + 1.0, (from + to) / 2.0, to - going - 1.0] {
        assert!((height_at(&line, y) - (landing + h)).abs() < 0.6, "level over the landing at {y}: {line:?}");
    }
    // Over the last going of the landing, the next flight's line run on at its slope: half a riser up half way.
    assert!((height_at(&line, to - going / 2.0) - (landing + h + each / 2.0)).abs() < 1.0, "{line:?}");
    // And on up the flight over its nosings, a riser up at its first.
    assert!((height_at(&line, to) - (landing + h + each)).abs() < 1.0);
    // Straight pieces only: up the flight, level, the run-on, up the next flight.
    assert!(line.len() <= 6, "{line:?}");
}

#[test]
fn a_gooseneck_runs_level_past_the_step_and_goes_straight_up() {
    let (line, (_, to), landing, each, _) = landing_line("gooseneck");
    let h = 0.0;
    // Up straight 50 mm (the extension) before the flight, the higher side level over that 50.
    let rise = line.windows(2).find(|w| (w[1].0 - w[0].0).abs() <= 1.0 + 1e-9 && w[1].1 - w[0].1 > 100.0).unwrap();
    assert!((rise[0].0 - (to - 50.0)).abs() < 1.0, "{line:?}");
    assert!((rise[0].1 - (landing + h)).abs() < 0.6 && (rise[1].1 - (landing + h + each)).abs() < 0.6);
    assert!((height_at(&line, to - 20.0) - (landing + h + each)).abs() < 0.6, "level over the extension");
}

#[test]
fn every_baluster_stands_on_the_tread_under_it_or_lifted_its_bottom_offset_over_the_nosing_line_wherever_across_the_railing_it_is() {
    let mut s = Session::new();
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90, "width": 1200}))["id"].as_u64().unwrap();
    let each = 3000.0 / 17.0;
    let tread = |y: f64| (y / 280.0 - 0.5).round() + 1.0;
    // The nosing line: through each tread's front edge, a riser over the tread at its back.
    let nosing = |y: f64| (y / 280.0 + 1.0) * each;
    for (offset, lift) in [(0.0, 0.0), (40.0, 0.0), (-40.0, 0.0), (40.0, 30.0), (0.0, -20.0), (80.0, 0.0), (-80.0, 25.0)] {
        run(
            &mut s,
            "type",
            json!({"category": "railing", "name": "Bars", "rails": [{"name": "Top", "width": 50, "height": 900}],
                "posts": [{"name": "Bar", "kind": "baluster", "width": 15, "spacing": 110, "offset": offset,
                    "bottom_offset": lift, "top": "Top"}]}),
        );
        for side in ["left", "right"] {
            let id = run(&mut s, "railing", json!({"host": stair, "side": side, "type": "Bars"}))["ids"][0].as_u64().unwrap();
            let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
            let bars: Vec<(P2, f64)> = parts(&s.model, rl)
                .iter()
                .filter(|p| p.at.kind == RailingPartKind::Baluster)
                .map(|p| {
                    let (ring, bottom, _) = p.piece.prisms()[0].clone();
                    (geom::centroid(&ring), bottom.z)
                })
                .collect();
            // Those wholly over a tread, clear of its nosing by more than half a bar.
            let over: Vec<&(P2, f64)> = bars
                .iter()
                .filter(|(c, _)| c.1 > 10.0 && c.1 < 4470.0 && (c.1 / 280.0 - (c.1 / 280.0).round()).abs() * 280.0 > 10.0)
                .collect();
            assert!(over.len() > 20, "{bars:?}");
            for (c, z) in over {
                // Lifted, it is as far over the nosing line as a rail that high, never through it; else on its tread.
                let want = if lift > 0.0 { nosing(c.1) + lift } else { tread(c.1) * each + lift };
                assert!((z - want).abs() < 1e-6, "{side}, offset {offset}, {lift} up: {z} at {c:?}, wanted {want}");
            }
            run(&mut s, "delete", json!({"ids": [id]}));
        }
    }
}

#[test]
fn balusters_lifted_as_high_as_a_bottom_rail_stand_on_it_along_flights_landings_and_corners_never_through_it() {
    // The stair of a user's project: three flights turning on two landings, a stick railing each side with a rail
    // 150 high and balusters 150 off the stair.
    let mut s = Session::new();
    let stair = run(
        &mut s,
        "stair",
        json!({"start": [-4780, 1340], "path": [{"to": [-3610, 1340]}, {"to": [-3610, 2830]}, {"to": [-3610, 3420]}, {"to": [2440, 3420]}],
                "width": 1000, "riser": 180, "tread": 280}),
    )["id"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "type",
        json!({"category": "railing", "name": "Stick", "height": 1000, "spacing": 120,
                "rails": [{"name": "Top Rail", "width": 50, "depth": 50, "height": 1000}, {"name": "Rail", "width": 40, "depth": 40, "height": 150}],
                "posts": [{"name": "Baluster", "kind": "baluster", "width": 20, "depth": 20, "spacing": 120, "bottom_offset": 150, "top": "Top Rail"},
                    {"name": "Post", "kind": "post", "width": 60, "depth": 60, "spacing": 1200, "steps": 3, "top": "Top Rail"}]}),
    );
    for side in ["left", "right"] {
        let id = run(&mut s, "railing", json!({"host": stair, "side": side, "type": "Stick"}))["ids"][0].as_u64().unwrap();
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        let all = parts(&s.model, rl);
        let rail: Vec<P3> = all
            .iter()
            .filter(|p| p.at.kind == RailingPartKind::Rail && p.at.name == "Rail")
            .flat_map(|p| match &p.piece {
                Piece::Sweep { path, .. } => path.clone(),
                _ => Vec::new(),
            })
            .collect();
        // The rail's middle over plan point `c`: on the nearest piece of its centre line.
        let middle = |c: P2| -> f64 {
            let mut best = (f64::INFINITY, f64::NAN);
            for w in rail.windows(2) {
                let (a, b) = (P2(w[0][0], w[0][1]), P2(w[1][0], w[1][1]));
                let ab = b - a;
                let t = if ab.dot(ab) > 1e-9 { ((c - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0) } else { 0.0 };
                let d = (a + ab * t).dist(c);
                if d < best.0 {
                    best = (d, w[0][2] + (w[1][2] - w[0][2]) * t);
                }
            }
            best.1
        };
        let bars: Vec<(P2, f64)> = all
            .iter()
            .filter(|p| p.at.kind == RailingPartKind::Baluster)
            .map(|p| {
                let (ring, bottom, _) = p.piece.prisms()[0].clone();
                (geom::centroid(&ring), bottom.z)
            })
            .collect();
        assert!(bars.len() > 30, "{side}: {bars:?}");
        for (c, z) in &bars {
            let m = middle(*c);
            assert!(*z >= m, "{side}: a baluster at {c:?} starts at {z}, below the bottom rail's middle {m}");
        }
        run(&mut s, "delete", json!({"ids": [id]}));
    }
}

#[test]
fn a_new_project_has_a_stick_railing_and_a_glass_panel_railing_in_light_grey() {
    let mut s = Session::new();
    let grey = s.model.materials.get("RAL 7035 Light grey").cloned().expect("the grey");
    assert_eq!((grey.color, grey.cut, grey.surface), ([197, 199, 196], Pattern::Solid, Pattern::Solid));
    assert_eq!((grey.cut_color, grey.surface_color), (Some([197, 199, 196]), Some([197, 199, 196])));
    let stick = s.model.types.railing.get("Stick Railing - 1000mm").cloned().expect("the stick railing");
    let names = |t: &RailingType| -> Vec<(String, f64, String)> {
        t.rails.iter().map(|r| (r.name.clone(), r.height, r.material.clone())).collect()
    };
    assert_eq!(
        names(&stick),
        [("Top Rail".into(), 1000.0, "RAL 7035 Light grey".into()), ("Rail".into(), 150.0, "RAL 7035 Light grey".into())]
    );
    let bar = stick.posts.iter().find(|p| p.kind == PostKind::Baluster).expect("balusters");
    assert_eq!((bar.width, bar.spacing, bar.bottom_offset, bar.top.as_deref()), (20.0, 120.0, 150.0, Some("Top Rail")));
    let post = stick.posts.iter().find(|p| p.kind == PostKind::Post).expect("posts");
    assert_eq!((post.width, post.spacing, post.steps), (60.0, 1200.0, 3));
    let glass = s.model.types.railing.get("Panel Railing - 1000mm").cloned().expect("the panel railing");
    let panel = glass.panel.clone().expect("a panel");
    assert_eq!((panel.thickness, panel.bottom, panel.material.as_str(), panel.top.as_deref()), (12.0, 100.0, "Glass", Some("Top Rail")));
    assert!(glass.posts.iter().all(|p| p.kind == PostKind::Post));
    // Each stands along a stair with every part it has.
    let stair = run(&mut s, "stair", json!({"start": [0, 0], "angle": 90}))["id"].as_u64().unwrap();
    for (name, kinds) in [
        ("Stick Railing - 1000mm", vec![RailingPartKind::Rail, RailingPartKind::Post, RailingPartKind::Baluster]),
        ("Panel Railing - 1000mm", vec![RailingPartKind::Rail, RailingPartKind::Post, RailingPartKind::Panel]),
    ] {
        let id = run(&mut s, "railing", json!({"host": stair, "side": "left", "type": name}))["ids"][0].as_u64().unwrap();
        let Some(Element::Railing(rl)) = s.model.elements.get(id) else { panic!() };
        let all = parts(&s.model, rl);
        for k in kinds {
            assert!(all.iter().any(|p| p.at.kind == k && !p.material.is_empty()), "{name}: no {k:?} {all:?}");
        }
    }
}
