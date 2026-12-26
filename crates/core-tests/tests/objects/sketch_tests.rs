use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::sketch::*;

#[test]
fn extrusion_profile_modify_preserves_hosts_identity_limits_and_reopens() {
    use openarchistudio_core::engine::Session;
    use serde_json::json;
    let mut s = Session::new();
    let roof = s
        .execute(
            "roof",
            &json!({"level":"Level 1", "offset": 3000, "extrusion": {
                "line": [[1000,2000],[4600,6800]], "profile": [[0,0],[6000,1500]], "from": -500, "to": 4000
            }}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let wall = s.execute("wall", &json!({"points": [[2000,5000],[3200,6600]], "attach_top": roof})).unwrap()["ids"][0].as_u64().unwrap();
    let before = s.model.clone();
    let history = s.history().len();
    let guid = s.model.guid(roof);
    let a = P2(0.0, 0.0);
    let b = P2(6000.0, 3000.0);
    let profile = extrusion_profile(&[SketchLine::new(b, a)]).unwrap();
    s.execute("modify", &json!({"id": roof, "extrusion": {"profile": profile}})).unwrap();
    assert_eq!(s.history().len(), history + 1);
    assert_eq!(s.model.guid(roof), guid);
    let Some(Element::Roof(r)) = s.model.elements.get(roof) else { panic!("roof") };
    let x = r.extrusion.as_ref().unwrap();
    assert_eq!((x.from, x.to, x.line), (-500.0, 4000.0, [P2(1000.0, 2000.0), P2(4600.0, 6800.0)]));
    let frame = openarchistudio_core::workplane::open_profile(&s.model, roof).unwrap();
    for q in [a, b, P2(2000.0, 900.0)] {
        assert!(frame.coordinates(frame.point(q)).dist(q) < 1e-9);
    }
    // The wall's midpoint is 4000 mm along the profile's axis; its top follows the new 1:2 rise.
    let top = openarchistudio_core::view3d::tops_at(&s.model, P2(2600.0, 5800.0))[&wall];
    assert!((top - 5000.0).abs() < 1e-6, "{top}");
    let after = s.model.clone();
    let (reopened, left) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(left.is_empty());
    assert_eq!(reopened.guid(roof), guid);
    assert!((openarchistudio_core::view3d::tops_at(&reopened, P2(2600.0, 5800.0))[&wall] - top).abs() < 1e-6);
    for invalid in [json!([[0, 0], [0, 1000]]), json!([[0, 0], [6000, 1e20]])] {
        assert!(s.execute("modify", &json!({"id":roof,"extrusion":{"profile":invalid}})).is_err());
        assert_eq!(*s.model, *after);
    }
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(*s.model, *before);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(*s.model, *after);
}
