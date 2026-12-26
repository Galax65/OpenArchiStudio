use openarchistudio_core::component_geometry::*;
use openarchistudio_core::engine::Session;
use openarchistudio_core::object::Piece;
use serde_json::json;

#[test]
fn repeated_components_keep_their_placement_mirroring_and_instance_parameters() {
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({"name": "Probe", "parameters": [{"name": "Height", "instance": true, "value": 750}],
            "types": {"A": {}}, "forms": [{"profile": [[0,0],[800,0],[800,400],[0,400]], "to": "Height"}]}),
    )
    .unwrap();
    for (angle, mirrored, params) in
        [(0, false, json!({})), (45, false, json!({})), (90, true, json!({})), (180, false, json!({"Height": 1200}))]
    {
        s.execute(
            "component",
            &json!({"object":"Probe", "at":[angle*10,1000], "angle": angle,
                "offset": 100, "mirrored":mirrored, "values": params}),
        )
        .unwrap();
    }
    let first =
        s.model.elements.iter().find(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(_))).map(|(id, _)| *id).unwrap();
    s.execute("material", &json!({"name": "Test paint", "color": [90, 120, 150]})).unwrap();
    s.execute("paint", &json!({"id": first, "face": "all", "material": "Test paint"})).unwrap();
    let mut cache = Components::new(&s.model);
    for _ in 0..2 {
        for e in s.model.elements.values() {
            if let openarchistudio_core::model::Element::Component(c) = e {
                let a = s.model.component_pieces(c);
                let b = cache.pieces(c);
                assert_eq!(a, b);
                let heights = a.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.bottom), hi.max(p.top)));
                assert_eq!(cache.heights(c), heights);
            }
        }
    }
    let shared = SharedComponents::new(&s.model, &|| false).unwrap();
    assert_eq!(shared.shapes.len(), 3);
    assert_eq!(shared.instances.len(), 4);
    for instance in &shared.instances {
        let Some(openarchistudio_core::model::Element::Component(c)) = s.model.elements.get(instance.owner) else { panic!("component") };
        let placed = s.model.component_pieces(c);
        let local = &shared.shapes[instance.shape];
        let bounds = instance.bounds(shared.bounds[instance.shape].unwrap());
        assert_eq!(placed.len(), local.len());
        for (p, shape) in placed.iter().zip(local) {
            assert_eq!(p.tris, shape.tris.iter().map(|t| t.map(|q| instance.place(q))).collect::<Vec<_>>());
            for (world, local) in p.tris.iter().zip(&shape.tris) {
                for point in world {
                    for axis in 0..3 {
                        assert!(point[axis] >= bounds[0][axis] - 1e-9 && point[axis] <= bounds[1][axis] + 1e-9);
                    }
                }
                let normal = |[a, b, c]: &[[f64; 3]; 3]| {
                    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                    [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
                };
                let expected = instance.normal(normal(local));
                let actual = openarchistudio_core::view3d::unit(normal(world));
                for axis in 0..3 {
                    assert!((actual[axis] - expected[axis]).abs() <= expected[axis].abs().max(1.0) * 1e-9);
                }
            }
        }
    }
}

#[test]
#[ignore = "measures the large tower fixture"]
fn shared_component_shape_count_in_the_ten_storey_tower() {
    let model = openarchistudio_core::sample::tower::annotated(openarchistudio_core::sample::tower::Plate::REFERENCE, 10).unwrap();
    let shared = SharedComponents::new(&model, &|| false).unwrap();
    let tris = |shape: &Vec<Piece>| shape.iter().map(|p| p.tris.len()).sum::<usize>();
    let unique = shared.shapes.iter().map(&tris).sum::<usize>();
    let placed = shared.instances.iter().map(|i| tris(&shared.shapes[i.shape])).sum::<usize>();
    eprintln!(
        "{} instances, {} shapes, {} placed triangles, {} unique triangles",
        shared.instances.len(),
        shared.shapes.len(),
        placed,
        unique
    );
    assert!(placed > unique * 10);
}

#[test]
fn copies_differing_only_in_values_their_object_doesnt_read_share_one_shape_in_the_plan_and_the_check() {
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({"name": "Probe", "parameters": [{"name": "Height", "instance": true, "value": 750}],
            "types": {"A": {}}, "forms": [{"profile": [[0,0],[800,0],[800,400],[0,400]], "to": "Height"}]}),
    )
    .unwrap();
    for k in 0..6 {
        s.execute("component", &json!({"object": "Probe", "at": [k * 1000, 0]})).unwrap();
    }
    s.execute("component", &json!({"object": "Probe", "at": [0, 5000], "values": {"Height": 1200}})).unwrap();
    let ids: Vec<_> = s
        .model
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(c) if c.params.is_empty()))
        .map(|(id, _)| *id)
        .collect();
    s.execute("material", &json!({"name": "Test paint", "color": [90, 120, 150]})).unwrap();
    s.execute("paint", &json!({"id": ids[0], "face": "all", "material": "Test paint"})).unwrap();
    // And each of the six its own value of a project's parameter: a bolt's name, as an IFC's copies bring.
    s.execute("parameter", &json!({"name": "Bolt Name", "kind": "text", "categories": ["component"]})).unwrap();
    for (k, id) in ids.iter().enumerate() {
        s.execute("modify", &json!({"id": id, "params": {"Bolt Name": format!("BOLTM{k}")}})).unwrap();
    }
    let model = &*s.model;
    let distinct: std::collections::BTreeSet<String> = ids
        .iter()
        .filter_map(|id| match model.elements.get(*id) {
            Some(openarchistudio_core::model::Element::Component(c)) => Some(serde_json::to_string(&c.params).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(distinct.len(), 6);
    let mut cache = Components::new(model);
    for e in model.elements.values() {
        if let openarchistudio_core::model::Element::Component(c) = e {
            assert_eq!(cache.pieces(c), model.component_pieces(c));
        }
    }
    // Two shapes, as the 3D view has: the six alike, and the taller one.
    assert_eq!(cache.local.len(), 2);
    assert_eq!(SharedComponents::new(model, &|| false).unwrap().shapes.len(), 2);
    // The check builds each shape once by the same key: two of them.
    let keys: std::collections::BTreeSet<Key> = model
        .elements
        .values()
        .filter_map(|e| match e {
            openarchistudio_core::model::Element::Component(c) => Some(model.shape_key(c)),
            _ => None,
        })
        .collect();
    assert_eq!(keys.len(), 2);
    model.check().unwrap();
}

#[test]
fn a_tilted_components_heights_and_outline_in_the_plan_are_those_of_its_placed_pieces() {
    let mut s = Session::new();
    s.execute(
            "object",
            &json!({"name": "Probe", "types": {"A": {}},
            "forms": [{"profile": [[0,0],[800,0],[800,400],[0,400]], "to": 300}, {"circle": {"centre": [400, 200], "radius": 90}, "from": 300, "to": 900}]}),
        )
        .unwrap();
    for k in 0..4 {
        s.execute("component", &json!({"object": "Probe", "at": [k * 2000, 500], "angle": 30 * k, "mirrored": k == 3})).unwrap();
    }
    let mut model = (*s.model).clone();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let tilts = [
        [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
        [[h, 0.0, h], [-h, 0.0, h]],
        [[0.6, 0.8, 0.0], [0.0, 0.0, -1.0]],
    ];
    let ids: Vec<_> =
        model.elements.iter().filter(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(_))).map(|(id, _)| *id).collect();
    for (id, tilt) in ids.iter().zip(tilts) {
        if let Some(openarchistudio_core::model::Element::Component(c)) = model.elements.get_mut(*id) {
            c.tilt = Some(tilt);
        }
    }
    model.check().unwrap();
    let mut cache = Components::new(&model);
    for _ in 0..2 {
        for id in &ids {
            let Some(openarchistudio_core::model::Element::Component(c)) = model.elements.get(*id) else { panic!("component") };
            assert!(!model.component_placement(c).upright);
            let placed = model.component_pieces(c);
            let heights = placed.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.bottom), hi.max(p.top)));
            assert_eq!(cache.heights(c), heights);
            assert_eq!(cache.outlines(c), placed.iter().flat_map(|p| p.outline.clone()).collect::<Vec<_>>());
        }
    }
}

#[test]
fn a_components_solids_for_the_3d_view_are_its_placed_pieces_without_their_outline() {
    let mut s = Session::new();
    s.execute(
            "object",
            &json!({"name": "Probe", "types": {"A": {}},
            "forms": [{"profile": [[0,0],[800,0],[800,400],[0,400]], "to": 300}, {"circle": {"centre": [400, 200], "radius": 90}, "from": 300, "to": 900}]}),
        )
        .unwrap();
    for k in 0..4 {
        s.execute("component", &json!({"object": "Probe", "at": [k * 2000, 500], "angle": 30 * k, "mirrored": k == 3})).unwrap();
    }
    let mut model = (*s.model).clone();
    let ids: Vec<_> =
        model.elements.iter().filter(|(_, e)| matches!(e, openarchistudio_core::model::Element::Component(_))).map(|(id, _)| *id).collect();
    // Two lying, two upright.
    for (id, tilt) in ids.iter().zip([[[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]], [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]]) {
        if let Some(openarchistudio_core::model::Element::Component(c)) = model.elements.get_mut(*id) {
            c.tilt = Some(tilt);
        }
    }
    model.check().unwrap();
    let mut cache = Components::new(&model);
    for id in &ids {
        let Some(openarchistudio_core::model::Element::Component(c)) = model.elements.get(*id) else { panic!("component") };
        let placed = model.component_pieces(c);
        let solids = cache.solids(c);
        assert_eq!(solids.len(), placed.len());
        for (a, b) in solids.iter().zip(&placed) {
            assert_eq!((&a.tris, &a.caps, a.round, &a.vis, &a.material), (&b.tris, &b.caps, b.round, &b.vis, &b.material));
        }
    }
}
