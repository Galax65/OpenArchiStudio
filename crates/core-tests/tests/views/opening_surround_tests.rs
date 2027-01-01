//! A wall's layers turned into the jambs of a door's or a window's opening, and the lintel over it (`surround.rs`): in a plan,
//! in a section and in the 3D view.

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::ids::Id;
use openarchistudio_core::render::*;
use openarchistudio_core::surround;
use openarchistudio_core::view3d::{self, Solid};
use openarchistudio_core::walls::run_on::{Skins, skins};
use serde_json::{Value, json};

const COLOURS: [(&str, [u8; 3]); 5] = [
    ("Test render", [200, 10, 10]),
    ("Test wool", [10, 10, 200]),
    ("Test block", [10, 200, 10]),
    ("Test plaster", [200, 200, 10]),
    ("Test concrete", [10, 200, 200]),
];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A wall type of render 20, wool 120, block 250 and plaster 20, its materials with or without a building material's priority, and
/// the surround `S`: the render as it is and the wool 30 thick turned in from outside, the plaster from inside, a lintel 200 high
/// that bears 250 each side.
fn project(building: bool) -> Session {
    let mut s = Session::new();
    for (i, (name, color)) in COLOURS.iter().enumerate() {
        let mut p = json!({"name": name, "color": color});
        if building {
            p["building"] = json!({"priority": 100 + 100 * i});
        }
        run(&mut s, "material", p);
    }
    let layer = |f: &str, m: &str, t: f64| json!({"function": f, "material": m, "thickness": t});
    let layers = [
        layer("finish", "Test render", 20.0),
        layer("thermal", "Test wool", 120.0),
        layer("structure", "Test block", 250.0),
        layer("finish", "Test plaster", 20.0),
    ];
    run(&mut s, "type", json!({"category": "wall", "name": "Coat", "layers": layers}));
    run(&mut s, "type", json!({"category": "window", "name": "W", "width": 1200, "height": 1500, "sill": 900}));
    run(
        &mut s,
        "type",
        json!({"category": "opening surround", "name": "S",
            "outside": {"layers": 2, "thicknesses": [null, 30]}, "inside": {"layers": 1},
            "lintel": {"material": "Test concrete", "height": 200, "bearing": 250}}),
    );
    s
}

fn wall(s: &mut Session, a: [f64; 2], b: [f64; 2]) -> Id {
    run(s, "wall", json!({"points": [a, b], "type": "Coat", "location": "centre", "height": 3000}))["ids"][0].as_u64().unwrap()
}

/// A wall along x, its faces at 205 (the render's) and -205 (the plaster's), its block from 65 to -185, and a window from 2400 to
/// 3600 in it, 900 to 2400 up.
fn with_window(building: bool) -> (Session, Id, Id) {
    let mut s = project(building);
    let w = wall(&mut s, [0.0, 0.0], [6000.0, 0.0]);
    let o = run(&mut s, "window", json!({"at": [3000, 0], "type": "W"}))["id"].as_u64().unwrap();
    (s, w, o)
}

fn turned() -> (Session, Id, Id) {
    let (mut s, w, o) = with_window(true);
    run(&mut s, "opening_surround", json!({"category": "window", "type": "W", "surround": "S"}));
    (s, w, o)
}

fn cut(s: &Session, id: Id, z: f64) -> Option<Skins> {
    skins(&s.model, id, None, z, &|_| true)
}

/// The layers of `skins` at a point; 4 is the lintel, after the wall's own.
fn at(skins: &Skins, x: f64, y: f64) -> Vec<usize> {
    skins.rings.iter().filter(|(_, r)| geom::contains(r, P2(x, y))).map(|(k, _)| *k).collect()
}

/// The materials of the wall's solids at a point of the 3D view.
fn solid_at(s: &Session, x: f64, y: f64, z: f64) -> Vec<&'static str> {
    points(s, |x| s.model.wall(x.owner()).is_some(), [x, y, z])
}

/// The materials of `of`'s solids at a point of the 3D view.
fn points(s: &Session, of: impl Fn(&Solid) -> bool, [x, y, z]: [f64; 3]) -> Vec<&'static str> {
    let holds = |solid: &Solid| {
        let over = solid.triangles().into_iter().filter(|[a, b, c]| {
            let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
            let (area, q) = ((pb - pa).cross(pc - pa), P2(x, y));
            let (u, v) = ((q - pa).cross(pc - pa) / area, (pb - pa).cross(q - pa) / area);
            area.abs() > 1e-6 && u >= 0.0 && v >= 0.0 && u + v <= 1.0 && a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]) > z
        });
        over.count() % 2 == 1
    };
    let solids = view3d::shaded(&s.model).into_iter().filter(of);
    solids
        .filter(holds)
        .filter_map(|x| {
            let (Solid::Prism { color, .. } | Solid::Mesh { color, .. }) = x else { return None };
            COLOURS.iter().find(|(_, c)| *c == [color.0, color.1, color.2]).map(|(name, _)| *name)
        })
        .collect()
}

#[test]
fn a_wall_without_a_surround_is_drawn_as_it_was() {
    let (s, w, _) = with_window(true);
    assert!(cut(&s, w, 1500.0).is_none());
}

#[test]
fn the_layers_turn_into_the_jambs_and_the_core_steps_back() {
    for building in [true, false] {
        let (mut s, w, _) = with_window(building);
        run(&mut s, "opening_surround", json!({"category": "window", "type": "W", "surround": "S"}));
        let k = cut(&s, w, 1500.0).unwrap();
        // From outside as far as the frame, which stands in the middle of a window of no object: render, then 30 of wool.
        for (x, y, layer) in [
            (2395.3, 30.7, 0),
            (2365.3, 30.7, 1),
            (2340.3, 30.7, 2),
            (2395.3, 100.7, 0),
            (2365.3, 100.7, 1),
            (2300.3, 100.7, 1),
            (2300.3, 195.7, 0),
            (2395.3, -50.7, 3),
            (2370.3, -50.7, 2),
            (2395.3, -195.7, 3),
        ] {
            assert_eq!(at(&k, x, y), vec![layer], "{building}: {x} {y}");
            assert_eq!(at(&k, 6000.0 - x, y), vec![layer], "{building}: the other jamb, {x} {y}");
        }
        assert!(at(&k, 2700.3, 30.7).iter().all(|k| *k == 2), "the opening itself is the wall's hole, cut apart");
        // Nowhere two layers over each other, and nowhere none.
        for x in (2200..2400).step_by(7) {
            for y in (-200..200).step_by(9) {
                assert_eq!(at(&k, f64::from(x) + 0.3, f64::from(y) + 0.7).len(), 1, "{x} {y}");
            }
        }
        assert!(cut(&s, w, 500.0).is_none_or(|k| at(&k, 2395.3, 30.7) == [2]), "under the sill the wall is whole");
    }
}

#[test]
fn a_depth_by_hand_stops_the_layers_there() {
    let (mut s, w, _) = turned();
    run(
        &mut s,
        "type",
        json!({"category": "opening surround", "name": "S", "outside": {"layers": 1, "depth": 160}, "inside": {"layers": 0}}),
    );
    let k = cut(&s, w, 1500.0).unwrap();
    assert_eq!((at(&k, 2390.3, 50.7), at(&k, 2390.3, 40.7), at(&k, 2390.3, -195.7)), (vec![0], vec![2], vec![3]));
}

/// A window whose frame, 60 deep, stands 40 in from the exterior face of the wall, whatever its thickness.
fn framed_object(s: &mut Session) {
    run(
        s,
        "object",
        json!({"name": "Framed", "category": "window", "types": {"A": {}},
        "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900}],
        "forms": [
            {"plane": "xz", "profile": [[-600, 0], [600, 0], [600, 1500], [-600, 1500]], "from": 105, "to": 165, "material": ""},
            {"profile": [[-600, 150], [600, 150], [600, 260], [-600, 260]], "from": 0, "to": 30, "material": ""}
        ]}),
    );
}

#[test]
fn the_frame_is_where_the_window_s_object_has_it() {
    let (mut s, w, o) = turned();
    framed_object(&mut s);
    run(&mut s, "modify", json!({"id": o, "object": "Framed", "variant": "A"}));
    assert!(cut(&s, w, 1500.0).is_none(), "a surround is its type's, and this type has none");
    run(&mut s, "opening_surround", json!({"object": "Framed", "variant": "A", "surround": "S"}));
    let k = cut(&s, w, 1500.0).unwrap();
    let element = s.model.elements.get(o).unwrap();
    let [lo, hi] = surround::frame(&s.model, element).unwrap();
    let (outer, inner) = (205.0 - hi, lo + 205.0);
    assert!((hi - lo - 60.0).abs() < 0.01, "{lo} {hi}: the frame, and not its sill board");
    // The plaster runs on behind the frame as far as the outer layers, so nothing is left open between them.
    assert_eq!((at(&k, 2395.3, hi + 5.3), at(&k, 2395.3, hi - 5.3)), (vec![0], vec![3]), "{outer} {inner}");
    run(&mut s, "modify", json!({"id": o, "frame_offset": -50}));
    let k = cut(&s, w, 1500.0).unwrap();
    assert_eq!((at(&k, 2395.3, hi - 44.7), at(&k, 2395.3, hi - 55.3)), (vec![0], vec![3]), "it follows the frame");
}

#[test]
fn a_lintel_bears_past_the_returns_within_the_core() {
    let (s, w, _) = turned();
    // The masonry's hole is 50 wider each side than the window.
    for (x, y, z, what) in [
        (3000.3, 0.7, 2500.0, "Test concrete"),
        (2105.3, 0.7, 2500.0, "Test concrete"),
        (2095.3, 0.7, 2500.0, "Test block"),
        (3895.3, 0.7, 2500.0, "Test concrete"),
        (3905.3, 0.7, 2500.0, "Test block"),
        (3000.3, 0.7, 2605.0, "Test block"),
        (2200.3, 0.7, 2395.0, "Test block"),
        (3000.3, 100.7, 2500.0, "Test wool"),
        (3000.3, 195.7, 2500.0, "Test render"),
        (3000.3, -195.7, 2500.0, "Test plaster"),
        (2395.3, 30.7, 1500.0, "Test render"),
        (2365.3, 30.7, 1500.0, "Test wool"),
    ] {
        assert_eq!(solid_at(&s, x, y, z), [what], "{x} {y} {z}");
    }
    let k = cut(&s, w, 2500.0).unwrap();
    assert_eq!((at(&k, 3000.3, 0.7), at(&k, 3000.3, 100.7)), (vec![4], vec![1]));
}

#[test]
fn a_section_draws_the_lintel_in_its_own_material() {
    let (mut s, _, o) = turned();
    let id = run(&mut s, "section", json!({"start": [3000, -2000], "end": [3000, 2000]}))["id"].as_u64().unwrap();
    let view = section_fit(&s.model, id, 1200, 1000);
    let line_at = |s: &Session, along: f64, z: f64| {
        let d = section(&s.model, id, view);
        let (x, y) = d.view.px(P2(along, z));
        let q = P2(f64::from(x), f64::from(y));
        let point = |p: &(f32, f32)| P2(f64::from(p.0), f64::from(p.1));
        d.prims.iter().any(|p| match p {
            Prim::Line { pts, .. } => pts.windows(2).any(|e| geom::dist_to_segment(q, point(&e[0]), point(&e[1])) < 0.6),
            _ => false,
        })
    };
    // Its top, across the block alone: the section runs from the south, so the block is from 1815 to 2065 along it.
    assert!(line_at(&s, 1940.0, 2600.0));
    assert!(!line_at(&s, 2130.0, 2600.0), "the wool passes in front");
    run(&mut s, "modify", json!({"id": o, "surround": ""}));
    assert!(!line_at(&s, 1940.0, 2600.0), "a window given none has none, whatever its type's");
}

#[test]
fn one_opening_may_have_its_own() {
    let (mut s, w, o) = turned();
    let other = run(&mut s, "window", json!({"at": [5000, 0], "type": "W", "surround": ""}))["id"].as_u64().unwrap();
    let k = cut(&s, w, 1500.0).unwrap();
    assert_eq!((at(&k, 2395.3, 30.7), at(&k, 4395.3, 30.7)), (vec![0], vec![2]));
    run(&mut s, "modify", json!({"id": other, "surround": null}));
    assert_eq!(at(&cut(&s, w, 1500.0).unwrap(), 4395.3, 30.7), [0], "null is its type's again");
    run(&mut s, "modify", json!({"id": o, "surround": ""}));
    assert_eq!(at(&cut(&s, w, 1500.0).unwrap(), 2395.3, 30.7), [2]);
    assert!(s.execute("modify", &json!({"id": o, "surround": "Nope"})).unwrap_err().contains("surround"));
}

#[test]
fn a_surround_is_renamed_kept_in_a_file_and_deleted() {
    let (mut s, w, o) = turned();
    run(&mut s, "modify", json!({"id": o, "surround": "S"}));
    run(&mut s, "rename_type", json!({"category": "opening surround", "type": "S", "name": "Coat return"}));
    run(&mut s, "rename_type", json!({"category": "window", "type": "W", "name": "Big"}));
    let text = s.model.to_json().unwrap();
    let back = openarchistudio_core::model::Model::from_json(&text).unwrap();
    assert_eq!(back.types.opening_surround, s.model.types.opening_surround);
    assert_eq!(back.types.surround_of, s.model.types.surround_of);
    assert!(skins(&back, w, None, 1500.0, &|_| true).is_some());
    let gone = json!({"category": "opening surround", "type": "Coat return"});
    assert!(s.execute("delete_type", &gone).unwrap_err().contains("used"));
    run(&mut s, "modify", json!({"id": o, "surround": null}));
    run(&mut s, "opening_surround", json!({"category": "window", "type": "Big", "surround": null}));
    run(&mut s, "delete_type", gone);
    assert!(s.model.types.opening_surround.is_empty());
}

#[test]
fn a_window_type_with_a_surround_can_still_be_deleted() {
    let (mut s, _, o) = turned();
    run(&mut s, "type", json!({"category": "window", "name": "Other", "width": 900, "height": 900}));
    run(&mut s, "modify", json!({"id": o, "type": "Other"}));
    run(&mut s, "delete_type", json!({"category": "window", "type": "W"}));
    assert!(s.model.types.surround_of.is_empty(), "what it was given goes with it");
}

#[test]
fn what_no_surround_can_be_is_refused() {
    let (mut s, _, _) = turned();
    for p in [
        json!({"outside": {"layers": 1, "thicknesses": [-5]}}),
        json!({"outside": {"layers": 1, "thicknesses": [1e300]}}),
        json!({"outside": {"layers": 1, "depth": -1}}),
        json!({"outside": {"layers": 1000}}),
        json!({"outside": {"layers": 1, "thicknesses": vec![1; 1000]}}),
        json!({"lintel": {"material": "Nope", "height": 200, "bearing": 200}}),
        json!({"lintel": {"material": "Test concrete", "height": 0, "bearing": 200}}),
        json!({"lintel": {"material": "Test concrete", "height": 200, "bearing": -1}}),
        json!({"lintel": {"material": "Test concrete", "height": 200, "bearing": 200, "depth": 0}}),
        json!({"colour": 3}),
        json!({"head": 3}),
        json!({"outer_sill": {"thickness": 0}}),
        json!({"outer_sill": {"thickness": 30, "slope": 101}}),
        json!({"inner_sill": {"thickness": 30, "overhang": -1}}),
        json!({"inner_sill": {"thickness": 30, "sides": 1e300}}),
        json!({"inner_sill": {"thickness": 30, "material": "Nope"}}),
    ] {
        let mut q = json!({"category": "opening surround", "name": "S"});
        q.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
        let before = s.model.types.opening_surround.clone();
        assert!(s.execute("type", &q).is_err(), "{p}");
        assert_eq!(before, s.model.types.opening_surround, "{p}");
    }
    assert!(s.execute("opening_surround", &json!({"category": "wall", "type": "Coat", "surround": "S"})).is_err());
    assert!(s.execute("opening_surround", &json!({"category": "window", "type": "W", "surround": "Nope"})).is_err());
}

#[test]
fn a_curved_wall_and_an_arched_opening_are_left_as_they_are() {
    let mut s = project(true);
    run(&mut s, "opening_surround", json!({"category": "window", "type": "W", "surround": "S"}));
    let p = json!({"points": [[0, 0], [6000, 0]], "type": "Coat", "location": "centre", "height": 3000, "arc": 60});
    let w = run(&mut s, "wall", p)["ids"][0].as_u64().unwrap();
    run(&mut s, "window", json!({"wall": w, "offset": 3000, "type": "W"}));
    assert!(cut(&s, w, 1500.0).is_none());
    let (mut s, w, o) = with_window(true);
    run(
        &mut s,
        "object",
        json!({"name": "Point", "category": "window", "types": {"A": {}},
            "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900}],
            "forms": [{"void": true, "cuts": "host", "plane": "xz", "profile": [[-600, 0], [600, 0], [0, 1500]], "from": -300, "to": 300}]}),
    );
    run(&mut s, "modify", json!({"id": o, "object": "Point", "variant": "A", "surround": "S"}));
    assert!(cut(&s, w, 1500.0).is_none());
}

#[test]
fn a_window_whose_own_void_is_a_rectangle_has_its_returns() {
    let (mut s, w, o) = with_window(true);
    run(
        &mut s,
        "object",
        json!({"name": "Bare", "category": "window", "types": {"A": {}},
            "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900}],
            "forms": [{"void": true, "cuts": "host", "plane": "xz", "profile": [[-600, 0], [600, 0], [600, 1500], [-600, 1500]],
                "from": -300, "to": 300}]}),
    );
    run(&mut s, "modify", json!({"id": o, "object": "Bare", "variant": "A", "surround": "S"}));
    assert_eq!(at(&cut(&s, w, 1500.0).unwrap(), 2395.3, 30.7), [0]);
    assert_eq!(solid_at(&s, 3000.3, 0.7, 2500.0), ["Test concrete"]);
    assert_eq!(solid_at(&s, 2395.3, 30.7, 1500.0), ["Test render"]);
    assert!(solid_at(&s, 3000.3, 0.7, 1500.0).is_empty());
}

/// Changes the surround `S`: the fields given, over its own.
fn change(s: &mut Session, p: Value) {
    let mut q = json!({"category": "opening surround", "name": "S"});
    q.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
    run(s, "type", q);
}

#[test]
fn turned_layers_displace_the_core_and_export_at_their_actual_thickness() {
    use openarchistudio_core::{ifc, takeoff};
    let (mut s, w, o) = turned();
    change(&mut s, json!({"head":true,"sill_return":true}));
    let body = surround::body(&s.model, w).unwrap();
    assert!((body.volume() - (6000. * 3000. - 1200. * 1500.) * 410.).abs() < 1.0, "{}", body.volume());
    let result = takeoff::eval(&s.model, &takeoff::Takeoff { by: takeoff::By::Layer, ..Default::default() }).unwrap();
    let row = |name: &str, t: f64| result.rows.iter().find(|r| r.material == name && r.thickness == Some(t)).unwrap();
    assert!(row("Test render", 20.).area_m2.unwrap() > 16.2);
    assert!(row("Test wool", 30.).volume_m3.unwrap() > 0.);
    assert!(row("Test concrete", 250.).volume_m3.unwrap() > 0.);
    let file = ifc::export(&s.model);
    assert!(file.contains("'Reference'") && file.contains("IFCSTYLEDITEM") && file.contains("Test concrete"));
    change(&mut s, json!({"fixed_hole":true,"omit_jambs":true}));
    let e = s.model.elements.get(o).unwrap();
    let dims = s.model.opening_type(e).unwrap();
    assert_eq!((dims.width, dims.height), (1200., 1400.));
    assert_eq!(s.model.opening_hole(e, 1200.).unwrap().bottom, 950.);
    change(&mut s, json!({"outer_sill":{"material":"Test concrete","slope":5,"thickness":30,"overhang":40}}));
    let body = surround::body(&s.model, w).unwrap();
    assert_eq!(body.boards.len(), 1);
    let file = ifc::export(&s.model);
    assert!(file.contains("IFCWINDOW(") && file.contains("IFCRELFILLSELEMENT("));
}

#[test]
fn the_layers_turn_under_the_head_and_the_lintel_stands_on_them() {
    let (mut s, w, _) = turned();
    change(&mut s, json!({"head": true}));
    for (x, y, z, what) in [
        // From outside render 20 and wool 30, then the lintel; from inside plaster 20 and the lintel.
        (3000.3, 30.7, 2410.0, "Test render"),
        (3000.3, 30.7, 2435.0, "Test wool"),
        (3000.3, 30.7, 2460.0, "Test concrete"),
        (3000.3, -50.7, 2410.0, "Test plaster"),
        (3000.3, -50.7, 2430.0, "Test concrete"),
        (3000.3, -50.7, 2615.0, "Test concrete"),
        (3000.3, -50.7, 2625.0, "Test block"),
        // The corner is whole: each layer goes round it.
        (2390.3, 30.7, 2410.0, "Test render"),
        (2365.3, 30.7, 2410.0, "Test wool"),
        (2390.3, 30.7, 2435.0, "Test wool"),
        (3000.3, 100.7, 2410.0, "Test render"),
        (3000.3, 100.7, 2500.0, "Test wool"),
    ] {
        assert_eq!(solid_at(&s, x, y, z), [what], "{x} {y} {z}");
    }
    for z in [2405.0, 2430.0, 2460.0] {
        let k = cut(&s, w, z).unwrap();
        for x in (2000..4000).step_by(23) {
            for y in (-200..200).step_by(17) {
                assert_eq!(at(&k, f64::from(x) + 0.3, f64::from(y) + 0.7).len(), 1, "{z}: {x} {y}");
            }
        }
    }
}

/// The materials of window `o`'s solids at a point of the 3D view.
fn window_at(s: &Session, o: Id, x: f64, y: f64, z: f64) -> Vec<&'static str> {
    points(s, |x| x.owner() == o, [x, y, z])
}

#[test]
fn the_sills_stand_in_a_recess_of_the_wall() {
    for object in [false, true] {
        let (mut s, _, o) = turned();
        if object {
            framed_object(&mut s);
            run(&mut s, "modify", json!({"id": o, "object": "Framed", "variant": "A", "surround": "S"}));
        }
        let sill = |m: &str, over: f64, sides: f64, slope: f64| json!({"material": m, "thickness": 30, "overhang": over, "sides": sides, "slope": slope});
        change(&mut s, json!({"outer_sill": sill("Test concrete", 40.0, 50.0, 10.0), "inner_sill": sill("Test block", 25.0, 0.0, 0.0)}));
        let [lo, _] = surround::frame(&s.model, s.model.elements.get(o).unwrap()).unwrap();
        let drop = (200.0 - lo) * 0.1;
        for (x, y, z, wall, window) in [
            // Outside: in the wall, past its face, past a jamb; over its slope and under it.
            (3000.3, 200.3, 885.0 - drop, None, Some("Test concrete")),
            (3000.3, 240.3, 885.0 - drop - 4.0, None, Some("Test concrete")),
            (3000.3, 250.3, 880.0 - drop, None, None),
            (2360.3, 200.3, 885.0 - drop, None, Some("Test concrete")),
            (2340.3, 200.3, 885.0 - drop, Some("Test render"), None),
            (3000.3, 200.3, 895.0, None, None),
            (3000.3, 200.3, 850.0 - drop, Some("Test render"), None),
            // Inside, as deep as the frame.
            (3000.3, lo - 5.3, 885.0, None, Some("Test block")),
            (3000.3, -220.3, 885.0, None, Some("Test block")),
            (3000.3, -235.3, 885.0, None, None),
            (2390.3, -150.3, 885.0, Some("Test block"), None),
            (3000.3, -150.3, 865.0, Some("Test block"), None),
        ] {
            assert_eq!(solid_at(&s, x, y, z), Vec::from_iter(wall), "{object}, the wall: {x} {y} {z}");
            assert_eq!(window_at(&s, o, x, y, z), Vec::from_iter(window), "{object}, the window: {x} {y} {z}");
        }
        assert!(solid_at(&s, 3000.3, 0.7, 1500.0).is_empty(), "the opening is still one");
    }
}

#[test]
fn a_fixed_hole_leaves_the_window_the_smaller() {
    for object in [false, true] {
        let (mut s, w, o) = turned();
        if object {
            framed_object(&mut s);
            run(&mut s, "modify", json!({"id": o, "object": "Framed", "variant": "A", "surround": "S"}));
        }
        change(&mut s, json!({"head": true, "fixed_hole": true}));
        let size = |s: &Session| {
            let e = s.model.elements.get(o).unwrap();
            let (t, n) = (s.model.opening_type(e).unwrap(), s.model.opening_nominal(e).unwrap());
            [t.width, t.height, n.width, n.height]
        };
        assert_eq!(size(&s), [1100.0, 1450.0, 1200.0, 1500.0], "{object}");
        let k = cut(&s, w, 1500.0).unwrap();
        let [_, hi] = surround::frame(&s.model, s.model.elements.get(o).unwrap()).unwrap();
        // The render and the wool now stand inside the hole of 1200, which is 2400 to 3600: outside the frame.
        let y = hi + 5.3;
        assert_eq!((at(&k, 2445.3, y), at(&k, 2415.3, y)), (vec![0], vec![1]), "{object}");
        assert_eq!(solid_at(&s, 3000.3, y, 2360.0), ["Test render"], "{object}");
        change(&mut s, json!({"fixed_hole": false}));
        assert_eq!(size(&s), [1200.0, 1500.0, 1200.0, 1500.0]);
        change(&mut s, json!({"fixed_hole": true}));
        // What would leave nothing of it leaves it as it is.
        change(&mut s, json!({"outside": {"layers": 1, "thicknesses": [700]}}));
        assert_eq!(size(&s), [1200.0, 1500.0, 1200.0, 1500.0]);
    }
}

#[test]
fn a_window_drawn_to_its_width_shrinks_with_its_void() {
    let (mut s, w, o) = turned();
    let ring = json!([["-Width/2", 0], ["Width/2", 0], ["Width/2", "Height"], ["-Width/2", "Height"]]);
    run(
        &mut s,
        "object",
        json!({"name": "Flexed", "category": "window", "types": {"A": {}},
            "parameters": [{"name": "Width", "value": 1200}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900}],
            "forms": [{"void": true, "cuts": "host", "plane": "xz", "profile": ring, "from": -300, "to": 300},
                {"plane": "xz", "profile": ring, "from": -30, "to": 30, "material": ""}]}),
    );
    run(&mut s, "modify", json!({"id": o, "object": "Flexed", "variant": "A", "surround": "S"}));
    let span = |s: &Session| {
        let pieces = s.model.opening_pieces(s.model.elements.get(o).unwrap());
        let xs = || pieces.iter().flat_map(|p| &p.outline).map(|q| q.0);
        let tops = pieces.iter().map(|p| p.top).fold(f64::NEG_INFINITY, f64::max);
        [xs().fold(f64::INFINITY, f64::min), xs().fold(f64::NEG_INFINITY, f64::max), tops].map(f64::round)
    };
    assert_eq!(span(&s), [2400.0, 3600.0, 2400.0]);
    change(&mut s, json!({"head": true, "fixed_hole": true}));
    assert_eq!(span(&s), [2450.0, 3550.0, 2350.0]);
    let k = cut(&s, w, 1500.0).unwrap();
    assert_eq!(at(&k, 2445.3, 100.7), [0]);
    let wall = |x: f64, z: f64| solid_at(&s, x, 100.7, z);
    assert_eq!((wall(2445.3, 1500.0), wall(3000.3, 2355.0)), (vec!["Test render"], vec!["Test render"]));
    assert!(wall(2455.3, 1500.0).is_empty() && wall(3000.3, 2345.0).is_empty(), "the wall is open as far as the window");
    // The masonry's hole is the size given.
    assert_eq!((at(&k, 2405.3, -50.7), at(&k, 2395.3, -50.7)).1, [2]);
}

#[test]
fn near_a_corner_and_beside_another_window_no_two_layers_overlap() {
    let mut s = project(true);
    let a = wall(&mut s, [0.0, 0.0], [6000.0, 0.0]);
    let b = wall(&mut s, [0.0, -4000.0], [0.0, 0.0]);
    for x in [900, 2160, 5390] {
        run(&mut s, "window", json!({"at": [x, 0], "type": "W", "surround": "S"}));
    }
    for z in [1500.0, 2500.0] {
        for id in [a, b] {
            let Some(k) = cut(&s, id, z) else { continue };
            for x in (-300..6300).step_by(23) {
                for y in (-300..300).step_by(17) {
                    assert!(at(&k, f64::from(x) + 0.3, f64::from(y) + 0.7).len() <= 1, "{id} at {z}: {x} {y}");
                }
            }
        }
    }
}

#[test]
fn a_plan_a_section_and_the_3d_view_are_brought_up_to_date() {
    let (mut s, _, o) = with_window(true);
    let level = s.model.levels()[0].0;
    let plan = plan_fit(&s.model, level, 1600, 700, false);
    let id = run(&mut s, "section", json!({"start": [2200, -2000], "end": [2200, 2000]}))["id"].as_u64().unwrap();
    let view = section_fit(&s.model, id, 1200, 1000);
    let pixels = |s: &Session| {
        let plan = rgba(&draw_near(&s.model, level, plan), None).unwrap();
        (plan, rgba(&section(&s.model, id, view), None).unwrap())
    };
    let bare = pixels(&s);
    let (_, mut kept) = draw_near_kept(&s.model, level, plan, false, None);
    let (mut work, mut scene) = (SectionWork::new(&s.model), view3d::Scene::new(&s.model));
    for (command, p) in [
        ("modify", json!({"id": o, "surround": "S"})),
        ("modify", json!({"id": o, "frame_offset": 40})),
        ("modify", json!({"id": o, "surround": ""})),
        ("undo", json!({})),
        ("opening_surround", json!({"category": "window", "type": "W", "surround": "S"})),
        ("type", json!({"category": "opening surround", "name": "S", "head": true, "fixed_hole": true})),
        ("type", json!({"category": "opening surround", "name": "S", "outer_sill": {"thickness": 30, "overhang": 40, "slope": 5}})),
        ("modify", json!({"id": o, "frame_offset": 20})),
        ("modify", json!({"id": o, "surround": null})),
    ] {
        let before = s.model.clone();
        run(&mut s, command, p.clone());
        // The twins inside hold what is drawn again to the whole.
        let (d, k) = draw_near_kept(&s.model, level, plan, false, Some(kept));
        assert!(rgba(&d, None).unwrap() == pixels(&s).0, "the plan after {command} {p}");
        kept = k;
        work = work.update(&before, &s.model);
        let (_, over) = section_picture_and_over_with(&s.model, &work, id, view, view, &[]);
        let (_, whole) = section_picture_and_over(&s.model, id, view, view, &[]);
        assert!(rgba(&over, None).unwrap() == rgba(&whole, None).unwrap(), "the section after {command} {p}");
        scene = scene.update(&before, &s.model);
        assert!(scene.tris.iter().eq(view3d::Scene::new(&s.model).tris.iter()), "the 3D view after {command} {p}");
    }
    let after = pixels(&s);
    assert!(after.0 != bare.0 && after.1 != bare.1);
}
