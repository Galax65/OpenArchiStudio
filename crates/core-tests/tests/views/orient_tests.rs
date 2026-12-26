use openarchistudio_core::engine::Session;
use openarchistudio_core::model::Element;
use openarchistudio_core::orient::*;
use serde_json::json;

fn sample() -> Session {
    let mut s = Session::new();
    s.execute("wall", &json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true})).unwrap();
    s
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_section_is_looked_along_and_boxed_from_its_line_to_its_far_clip() {
    let mut s = sample();
    // A line west to east looks north (to its left), so the camera stands south of it: azimuth -90.
    let id = s.execute("section", &json!({"start": [-1000, 3000], "end": [9000, 3000], "depth": 2000})).unwrap()["id"].clone();
    let r = s.execute("orient_to_view", &json!({"to": id})).unwrap();
    assert!(near(r["azimuth"].as_f64().unwrap(), -90.0) && near(r["elevation"].as_f64().unwrap(), 0.0), "{r}");
    let (min, max) = (&r["section_box"]["min"], &r["section_box"]["max"]);
    assert_eq!((min[0].as_f64(), max[0].as_f64()), (Some(-1000.0), Some(9000.0)), "{r}");
    assert_eq!((min[1].as_f64(), max[1].as_f64()), (Some(3000.0), Some(5000.0)), "{r}");
    // The 3D view is cut to it.
    let m = &s.model;
    let b = m.default_3d().and_then(|v| m.section_box(v)).expect("the box is on");
    assert_eq!((b.0[1], b.1[1]), (3000.0, 5000.0));
}

#[test]
fn a_plan_is_looked_at_from_above_and_a_ceiling_plan_from_below() {
    let mut s = sample();
    let r = s.execute("orient_to_view", &json!({"to": "Level 1"})).unwrap();
    assert!(near(r["azimuth"].as_f64().unwrap(), -90.0) && near(r["elevation"].as_f64().unwrap(), 89.0), "{r}");
    // From the bottom of the view range to the cut plane.
    let m = &s.model;
    let range = m.plan_range(m.view_named("Level 1").unwrap());
    assert_eq!(r["section_box"]["max"][2].as_f64(), Some(range.cut), "{r}");
    let r = s.execute("orient_to_view", &json!({"to": "Level 1", "ceiling": true, "box": false})).unwrap();
    assert!(near(r["elevation"].as_f64().unwrap(), -89.0) && r["section_box"].is_null(), "{r}");
}

#[test]
fn a_section_at_an_angle_is_looked_along_without_a_box_and_a_3d_view_keeps_its_own() {
    let mut s = sample();
    let id = s.execute("section", &json!({"start": [0, 0], "end": [4000, 4000]})).unwrap()["id"].clone();
    let r = s.execute("orient_to_view", &json!({"to": id})).unwrap();
    // Looking north-west (left of north-east), so standing south-east of it.
    assert!(near(r["azimuth"].as_f64().unwrap(), -45.0) && r["section_box"].is_null(), "{r}");
    let cam = s.execute("camera", &json!({"eye": [-5000, -4000, 1600], "target": [4000, 3000, 1600]})).unwrap()["id"].clone();
    let r = s.execute("orient_to_view", &json!({"to": cam})).unwrap();
    let back = (-9000.0f64, -7000.0f64);
    assert!(near(r["azimuth"].as_f64().unwrap(), back.1.atan2(back.0).to_degrees()) && near(r["elevation"].as_f64().unwrap(), 0.0));
    assert!(r["section_box"].is_null(), "{r}");
}

#[test]
fn what_cant_be_oriented_to_is_refused_and_the_targets_list_every_kind() {
    let mut s = sample();
    let wall = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id).unwrap();
    s.execute("section", &json!({"start": [0, 3000], "end": [8000, 3000]})).unwrap();
    s.execute("elevation", &json!({"facing": "south"})).unwrap();
    for bad in [
        json!({}),
        json!({"to": "nope"}),
        json!({"to": wall}),
        json!({"view": "Level 1", "to": "Level 1"}),
        json!({"to": "Level 1", "box": "x"}),
    ] {
        assert!(s.execute("orient_to_view", &bad).is_err(), "{bad}");
    }
    let kinds: Vec<Kind> = targets(&s.model, None).into_iter().map(|t| t.0).collect();
    for k in [Kind::FloorPlan, Kind::Elevation, Kind::Section] {
        assert!(kinds.contains(&k), "{k:?} in {kinds:?}");
    }
    assert!(kinds.windows(2).all(|w| w[0] <= w[1]), "grouped by kind: {kinds:?}");
}
