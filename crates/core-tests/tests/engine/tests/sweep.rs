//! Checks against the model stay here, compiled with the core's test assertions.
use super::{Model, Session, Value, block, commands, house, json, temp};

pub(super) fn check() {
    let hostile = openarchistudio_test_support::hostile_parameters().expect("invalid JSON in the command sweep");
    let mut base = Session::new();
    house(&mut base);
    let _ = base.execute("mass", &json!({"boundary": block(), "height": 9000}));
    // Another, lofted, which is 8.
    let _ = base.execute("mass", &json!({"boundary": block(), "height": 9000, "lean": [1500, 500]}));
    // Detailing, one of each (detail lines, regions, a group, a repeating detail, a sketch floor, Linework), and the payloads
    // that name them: some for every command, some for the one they are for.
    let (detailing, mut targeted) = crate::detail_tests::sweep_payloads(&mut base);
    // A shared parameters file's actions, on files of the sweep's own (`shared_parameter_tests::sweep_payloads`).
    targeted.extend(crate::shared_parameter_tests::sweep_payloads());
    targeted.extend([
        ("drawing_update", json!({"action":"list"})),
        ("drawing_update", json!({"action":"manual","ids":[100002]})),
        ("solid_operation", json!({"action":"list"})),
        ("solid_operation", json!({"action":"remove","ids":[]})),
        ("solid_operation", json!({"action":"apply","targets":[100000],"operators":[100001],"operation":"subtract"})),
        ("find_select", json!({"criteria":{"rules":[{"field":"Category","value":"wall"}]},"fields":true})),
        ("find_select", json!({"criteria":{"rules":[{"field":"Height","op":"greater","value":"NaN"}]}})),
        ("find_select", json!({"within":[{}],"sample":"invalid"})),
        ("select_instances", json!({"category":"wall", "type":"Generic - 200mm", "within":[100000]})),
        ("select_instances", json!({"ids":[100000], "within":"invalid"})),
        ("select_instances", json!({"object":[], "type":true})),
        ("pick_up_settings", json!({"from":100000})),
        ("pick_up_settings", json!({"from":{}})),
        ("inject_settings", json!({"category":"wall", "ids":[100002], "settings":{"height":-1e300, "top_storeys":null, "slant":89.9}})),
        ("inject_settings", json!({"category":"wall", "ids":[100002], "settings":{"top_storeys":u64::MAX, "params":7, "type":[]}})),
        ("inject_settings", json!({"category":[], "ids":[100002], "settings":{}})),
        ("arrange", json!({"ids":[100002, 100003, 100004], "align":"left"})),
        ("arrange", json!({"ids":[100002, 100003, 100004, 100002], "distribute":"xy", "ungrouped":true})),
        ("arrange", json!({"ids":[100002, u64::MAX], "align":"top", "view":"Level 1"})),
        ("arrange", json!({"ids":[100002, 100003], "align":5, "distribute":[], "view":{}})),
        // Elevation label types, with their real keys, and the labels that name them.
        ("spot_elevation_type", json!({"name":"Metres 3", "units":"m", "decimals":3, "symbol":"triangle", "font":"Arial"})),
        ("level_type", json!({"name":"GB/T 50001", "units":"m", "decimals":3, "show_name":true, "symbol":"triangle"})),
        ("spot", json!({"at":[2000, 2000], "type":"Metres 3"})),
        ("level", json!({"elevation":6000, "name":"Roof", "type":"GB/T 50001"})),
    ]);
    // A section and an elevation of it, after those, so that no id the payloads name moves: their views are drawn too.
    let section = base.execute("section", &json!({"start": [-1000, 3000], "end": [9000, 3000]})).map_or(Value::Null, |r| r["id"].clone());
    let elevation = base.execute("elevation", &json!({"facing": "south"})).map_or(Value::Null, |r| r["id"].clone());
    // Orient to View, to each kind of view and to what isn't one, with its box and without.
    targeted.extend([
        ("arrange", json!({"ids": [100002, 100003, 100004], "view": elevation.clone(), "align": "center_horizontally"})),
        ("arrange", json!({"ids": [section.clone(), elevation.clone()], "view": section.clone(), "distribute": "x"})),
        ("orient_to_view", json!({"to": section.clone()})),
        ("orient_to_view", json!({"to": elevation.clone(), "box": false})),
        ("orient_to_view", json!({"to": "Level 1", "ceiling": true, "view": "{3D}"})),
        ("orient_to_view", json!({"to": 100002, "ceiling": "x", "box": []})),
        ("orient_to_view", json!({"to": section.clone(), "view": section.clone()})),
    ]);
    // An elevation looking at a wall's edge or at a line given, and a section's or an elevation's parts moved as their grips in
    // plan move them: what they can't be.
    let marks = [
        json!({"on": 100002, "at": [4000, -2000]}),
        json!({"on": 100002, "at": [1e300, 0]}),
        json!({"on": "x", "at": [0, 0], "reference": [[0, 0]]}),
        json!({"on": u64::MAX, "at": [0, 0]}),
        json!({"on": "00000000-0000-4000-8000-000000000000", "at": [0, 0], "facing": "up"}),
        json!({"on": 100002, "at": [4000, -2000], "facing": "south", "start": [0, 0], "end": [1, 0]}),
        json!({"reference": [[0, 0], [8000, 0]], "at": [4000, 0], "depth": -5}),
        json!({"reference": [[0, 0], [1e300, 0]], "at": [0, -1000]}),
        json!({"reference": "x"}),
        json!({"id": elevation, "reference": [[0, 0], [1e300, 0]], "mark": [1e300, 0]}),
        json!({"id": elevation, "reference": [[0, 0], [8000, 0]], "mark": [0, 9000]}),
        json!({"ids": [elevation], "by": [1e300, 0], "end": "mark"}),
        json!({"ids": [elevation], "by": [0, 9000], "end": "mark"}),
        json!({"ids": [elevation], "by": [0, -1e9], "end": "far"}),
        json!({"ids": [elevation, section], "by": [5, 5], "end": "line"}),
        json!({"ids": [section], "by": [0, f64::MAX], "end": "mark"}),
        // Dimensions and Move in a section's or an elevation's drawing plane: points past any coordinate, a reference twice or
        // of no line in the view, the view itself moved, and what isn't a list or a point.
        json!({"view": section, "refs": [{"id": 100000}, {"id": 100001}], "at": [1e300, f64::MAX]}),
        json!({"view": section, "refs": [{"id": 100002}, {"id": 100002}], "at": [0, 0], "type": 5}),
        json!({"view": elevation, "refs": [{"id": 100002, "point": "start"}, {"id": section}], "at": [0, 1e9]}),
        json!({"view": elevation, "refs": "x", "at": []}),
        json!({"view": section, "ids": [100002, 100003, section], "by": [1e300, 0]}),
        json!({"view": elevation, "ids": [100002, 100004], "by": [f64::MAX, -1e300]}),
        json!({"view": section, "ids": [elevation], "by": [500, 500]}),
        json!({"view": section, "ids": [], "by": "x"}),
    ];
    let views = |m: &Model| {
        m.elements
            .values()
            .filter(|e| matches!(e, openarchistudio_core::model::Element::Section(_) | openarchistudio_core::model::Element::Elevation(_)))
            .count()
    };
    assert_eq!(views(&base.model), 2, "the sweep's base has a section and an elevation to draw");
    // The project placed, for import_osm, with a fake fetcher, for fetch_osm: last too, so that no id the payloads name moves.
    crate::geo_tests::locate(&mut base, -46.6333, -23.5505);
    base.geo = Some(crate::geo_tests::sweep_fetcher());
    // The default 3D view's silhouettes and ambient shadows on, last so that no id moves: every picture of it draws them.
    let _ = base.execute("graphic_display_options", &json!({"edges": false, "silhouette": 4, "ambient_shadows": true}));
    // A roof over a rectangle with a slope of its own on each edge, last so that no id moves, and the
    // payloads that give its edges slopes they can't have, or the lines of its sketch.
    let roof = base
        .execute("roof", &json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "slope": 30, "slopes": [30, 45, 30, 45]}))
        .map_or(Value::Null, |r| r["id"].clone());
    // A sloped reference plane and a work plane-based component on it, after the roof, so that no id moves; and the payloads
    // that name them.
    targeted.extend(crate::work_plane_tests::sweep_payloads(&mut base));
    targeted.extend(crate::rehost_tests::sweep_payloads(&mut base));
    // A floor and a wall with a component on a face of each, and the payloads that place, move and host them.
    targeted.extend(crate::face_host_tests::sweep_payloads(&mut base));
    // A model group of walls and a door, and the payloads that place, break, edit and mend groups.
    targeted.extend(crate::sweep_payloads::groups(&mut base));
    // A framed wall with a window and a partition butting into it, and the payloads that frame, query and retype them.
    targeted.extend(crate::framing_tests::sweep_payloads(&mut base));
    // A framed floor with an opening over a beam, and the payloads that frame it at an angle, query it and retype it.
    targeted.extend(crate::framing_floor_tests::sweep_payloads(&mut base));
    // A framed gable roof open through a skylight, and the payloads that frame, query and retype it.
    targeted.extend(crate::framing_roof_tests::sweep_payloads(&mut base));
    // A wall of layers with a window whose type has an opening surround, and the payloads that make, give and edit one.
    targeted.extend(crate::surround_tests::sweep_payloads(&mut base));
    let line = |slope: Value| json!({"start": [0, 0], "end": [8000, 0], "slope": slope});
    let rest = [
        json!({"start": [8000, 0], "end": [8000, 6000]}),
        json!({"start": [8000, 6000], "end": [0, 6000]}),
        json!({"start": [0, 6000], "end": [0, 0]}),
    ];
    let slopes = [
        json!({"id": roof, "slopes": [1e300, 0, 0, 0]}),
        json!({"id": roof, "slopes": [1, 2, 3]}),
        json!({"id": roof, "slopes": "x"}),
        json!({"id": roof, "slopes": [null, 0, 0, 0]}),
        json!({"id": roof, "slopes": [-1, 0, 0, 0], "slope": 1e-300}),
        json!({"id": roof, "slopes": [1e-320, 74.9, 0.0001, 75]}),
        json!({"id": roof, "slopes": [1e-320, 74.9, 0.0001, 75], "slope": 5e-324}),
        json!({"id": roof, "slopes": [0, 0, 0, 0], "slope": 0}),
        json!({"id": roof, "slopes": [30, 45, 30, 45], "gables": [0, 1, 2, 3]}),
        json!({"id": roof, "slopes": vec![45; 100_000]}),
        json!({"id": roof, "slope": 75, "slopes": [75, 1, 75, 1]}),
        json!({"boundary": [[0, 0], [4000, 0], [0, 4000]], "slope": 45, "slopes": [1e300, -1, 5]}),
        json!({"boundary": [[0, 0], [4000, 0], [0, 4000]], "slope": 45, "slopes": [10, 80, 30], "gables": [0]}),
        json!({"boundary": [[0, 0], [4000, 0], [0, 4000]], "courtyards": [[[1000, 500], [2000, 500], [1000, 1500]]], "slopes": [10, 20, 30, 40, 50, 60]}),
        json!({"sketch": [line(json!(1e300)), rest[0].clone(), rest[1].clone(), rest[2].clone()], "slope": 30}),
        json!({"sketch": [line(json!(-5)), rest[0].clone(), rest[1].clone(), rest[2].clone()], "slope": 30, "slopes": [10, 20, 30, 40]}),
        json!({"sketch": [line(json!("x")), rest[0].clone()]}),
        json!({"id": roof, "sketch": [line(json!(1e300)), rest[0].clone(), rest[1].clone(), rest[2].clone()]}),
        json!({"id": roof, "sketch": [line(json!(0)), rest[0].clone(), rest[1].clone(), rest[2].clone()]}),
        json!({"id": roof, "sketch": [line(json!(60)), rest[0].clone(), rest[1].clone(), rest[2].clone()]}),
        json!({"sketch": [line(json!(60)), rest[0].clone(), rest[1].clone(), rest[2].clone()]}),
    ];
    // Walls' top offsets they can't have: past what a coordinate is, taking the top to or under the base, or not a number.
    let wall = json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2"});
    let offsets = [
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": 1e300}),
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": -1e300}),
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": f64::MAX}),
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": -3000}),
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": -3500, "base_offset": 1e9}),
        json!({"points": [[0, 0], [4000, 0]], "top_level": "Level 2", "top_offset": 500, "arc": 90, "closed": true}),
        json!({"points": [[0, 0], [4000, 0]], "top_offset": "x"}),
        json!({"points": [[0, 0], [4000, 0]], "top_offset": [], "height": 1e300}),
        json!({"points": [[0, 0], [4000, 0]], "height": 2700, "top_offset": 1e300}),
        json!({"id": 100002, "top_offset": -3000}),
        json!({"id": 100002, "top_offset": 1e300}),
        json!({"id": 100002, "top_offset": null}),
        json!({"id": 100002, "top_offset": {}}),
        json!({"id": 100002, "top_offset": -2999, "base_offset": 1e9}),
        json!({"ids": [100002, 100003, 100004], "top_offset": -2999.999}),
        json!({"ids": [100002, 100003], "top_offset": 1e-300, "top_level": null, "height": -1}),
        wall,
    ];
    // Nested objects (T6a): deep, cyclic, an object nesting itself, huge counts, hostile places and associations.
    let nested = {
        let leaf = json!({"types": {"A": {}}, "parameters": [{"name": "W", "value": 10}], "forms": [{"profile": [[0, 0], ["W", 0], ["W", 1], [0, 1]], "to": 1}]});
        let mut deep = leaf.clone();
        for k in 0..12 {
            deep = json!({"types": {"A": {}}, "nested": [{"name": format!("N{k}"), "object": deep}], "nested_instances": [{"object": format!("N{k}"), "variant": "A"}]});
        }
        let many: Vec<Value> = (0..300).map(|i| json!({"object": "L", "variant": "A", "at": [i, 0]})).collect();
        let wide: Vec<Value> = (0..256).map(|i| json!({"object": "L", "variant": "A", "at": [i, 0]})).collect();
        let fan = json!({"types": {"A": {}}, "nested": [{"name": "L", "object": leaf}], "nested_instances": wide});
        let fans: Vec<Value> = (0..256).map(|i| json!({"object": "Fan", "variant": "A", "at": [0, i]})).collect();
        vec![
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "D", "object": deep}]}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "F", "object": leaf}]}),
            json!({"name": "F", "nest": {"definition": {"name": "F", "types": {"A": {}}}}}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "B", "object": {"types": {"A": {}}, "nested": [{"name": "F", "object": leaf}]}}]}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "L", "object": leaf}, {"name": "L", "object": leaf}]}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "L", "object": leaf}], "nested_instances": many}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "Fan", "object": fan}], "nested_instances": fans}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "L", "object": leaf}],
                   "nested_instances": [{"object": "L", "variant": "A", "at": [1e300, "W / 0"], "offset": f64::MAX, "angle": "1e308 * 10",
                   "params": {"W": "Nope", "X": 1}, "visible": "x", "host": {"plane": "1b2c3d4e-5f60-4a71-8b92-a3b4c5d6e7f8"}}]}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "L", "object": leaf}],
                   "nested_instance": {"object": "L", "variant": "A", "host": "Reference Plane : nowhere", "values": {"W": 1e300}}}),
            json!({"name": "F", "types": {"A": {}}, "nested": [{"name": "", "object": leaf}], "delete_nested": ["L", 5], "delete_nested_instance": "x"}),
            json!({"name": "F", "types": {"A": {}}, "nest": {"path": "/nonexistent/x.oas", "definition": {}, "overwrite": "maybe", "shared_nested": 5}}),
            json!({"definition": {"name": "S", "types": {"A": {}}, "nested": [{"name": "L", "object": {"shared": true, "types": {"A": {}}}}]}, "shared_nested": {"L": "neither"}}),
            json!({"name": "F", "types": {"A": {}}, "nested": "x", "nested_instances": [{"object": 5}], "nested_instance": {"id": u64::MAX}}),
        ]
    };
    // A strip footing of the runs' own: its gripped end, an end that isn't one, an end for a wall and a
    // run together, and join flags that aren't booleans.
    let footing = base.execute("strip_footing", &json!({"points": [[0, 0], [4000, 0]]})).map_or(Value::Null, |r| r["ids"][0].clone());
    let grips = [
        json!({"ids": [footing], "by": [10.0, 0.0], "end": "start"}),
        json!({"ids": [footing], "by": [10.0, 0.0], "end": "both"}),
        json!({"ids": [footing, 100002], "by": [10.0, 0.0], "end": "end"}),
        json!({"ids": [100002, 100003], "by": [10.0, 0.0], "end": "start"}),
        json!({"ids": [footing], "end": "start"}),
        json!({"id": footing, "join": "x"}),
        json!({"id": footing, "join": null}),
        json!({"id": 100002, "join": "no"}),
    ];
    // A property line round the base, last so that no id moves, and payloads that give it a boundary that crosses itself or
    // move it out of reach; and new ones that cross themselves, reach past any coordinate, have too few corners, a repeated
    // one or a name or level that isn't one.
    let plot = base
        .execute("property_line", &json!({"points": [[-2000, -2000], [12000, -2000], [12000, 9000], [-2000, 9000]], "name": "Lot"}))
        .map_or(Value::Null, |r| r["id"].clone());
    let plots = [
        json!({"id": plot, "points": [[0, 0], [4000, 4000], [4000, 0], [0, 4000]]}),
        json!({"id": plot, "name": " ", "level": "nowhere"}),
        json!({"ids": [plot], "by": [1e300, 0.0]}),
        json!({"points": [[0, 0], [4000, 4000], [4000, 0], [0, 4000]], "name": "Crossed"}),
        json!({"points": [[0, 0], [1e300, 0], [0, 1e300]], "name": "Far"}),
        json!({"points": [[0, 0], [4000, 0], [0, 0]], "name": " "}),
        json!({"points": [[0, 0], [4000, 0], [4000, 3000]], "name": "x".repeat(100_000), "level": 1e300}),
        json!({"points": [[0, 0], [4000, 0], [4000, 3000], [0, 0]], "name": [], "level": []}),
        json!({"points": [[0, 0], [4000, 0], [4000, 3000], [0, 3000], [0, 0], [0, 0]], "name": "Doubled"}),
    ];
    // A scope box with a grid on it, made before the circuits' components (whose ids are read, not written), and what is thrown
    // at it: outlines that cross themselves or reach past any coordinate, heights the wrong way round, an edge that isn't one,
    // offsets of no size, a box that leaves its grid behind, a view that isn't one.
    let scope = base
        .execute("scope_box", &json!({"min": [-1000, -1000], "max": [9000, 7000], "name": "Sweep"}))
        .map_or(Value::Null, |r| r["id"].clone());
    let on_box = base.execute("grid", &json!({"start": [1000, -500], "end": [1000, 500]})).map_or(Value::Null, |r| r["id"].clone());
    let _ = base.execute("modify", &json!({"id": on_box, "scope_box": scope}));
    let scopes = [
        json!({"id": scope, "edge": 0, "offset": 1e300}),
        json!({"id": scope, "edge": u64::MAX, "offset": 10}),
        json!({"id": scope, "edge": 1, "offset": -20000}),
        json!({"id": scope, "edge": 2, "to": [1e300, 0]}),
        json!({"id": scope, "edge": 3, "to": [0, 1000], "offset": 5}),
        json!({"id": on_box, "edge": 0, "offset": 5}),
        json!({"id": scope, "outline": [[0, 0], [4000, 4000], [4000, 0], [0, 4000]]}),
        json!({"id": scope, "bottom": 1e300, "top": -1e300, "name": ""}),
        json!({"id": scope, "hidden_in": [on_box], "shown_in": [scope]}),
        json!({"id": on_box, "start_offset": f64::MAX, "end_offset": -1e300}),
        json!({"id": on_box, "start_offset": -20000, "end_offset": -20000}),
        json!({"id": on_box, "scope_box": on_box}),
        json!({"ids": [scope], "by": [1e8, 0]}),
        json!({"ids": [scope], "angle": 90, "about": [0, 0]}),
        json!({"min": [0, 0], "max": [1e300, 1], "rotation": 1e300}),
        json!({"outline": [[0, 0], [4000, 4000], [4000, 0], [0, 4000]], "name": "Crossed"}),
        json!({"outline": [[0, 0], [1, 0]], "min": [0, 0], "name": "x".repeat(100_000)}),
        json!({"min": [0, 0], "max": [1000, 1000], "bottom": 5, "top": 5, "name": "Sweep"}),
        // A box that isn't a rectangle, a turned one, an edge aligned to a line of no direction, a crop shown as a word.
        json!({"id": scope, "outline": [[0, 0], [4000, 0], [4500, 3000], [0, 3000]]}),
        json!({"min": [0, 0], "max": [4000, 2000], "rotation": 30, "name": "Turned"}),
        json!({"id": scope, "reference": [[0, 0], [0, 1e300]], "line": [[-1000, -1000], [9000, -1000]]}),
        json!({"id": scope, "reference": [[0, 7500], [1000, 7500]], "line": [[-1000, 7000], [9000, 7000]]}),
        json!({"id": scope, "crop_visible": "x"}),
        json!({"id": on_box, "crop_visible": false}),
    ];
    // A distribution board with a circuit of a luminaire, and a second luminaire and an outlet out of it, which the circuit payloads
    // name: made after the views, so that no id the other payloads use moves.
    let place = |s: &mut Session, object: &str| {
        s.execute("component", &json!({"object": object, "at": [1500, 1500]})).ok().and_then(|r| r["id"].as_u64())
    };
    let ids = [
        place(&mut base, "Distribution Board"),
        place(&mut base, "Ceiling Luminaire"),
        place(&mut base, "Ceiling Luminaire"),
        place(&mut base, "Outlet"),
    ];
    let mut circuits: Vec<Value> = Vec::new();
    if let [Some(b), Some(a), Some(l), Some(o)] = ids {
        let _ = base.execute("panel", &json!({"id": b, "distribution": "127/220 V", "mains": 63, "slots": 24}));
        if let Some(c) = base.execute("circuit", &json!({"devices": [a], "panel": b})).ok().and_then(|r| r["id"].as_u64()) {
            circuits = vec![
                json!({"id": c, "add": [a]}),
                json!({"id": c, "add": [l]}),
                json!({"id": c, "add": [b]}),
                json!({"id": c, "remove": [l, o]}),
                json!({"id": c, "rating": 1e300}),
                json!({"id": c, "rating": 5e-324, "poles": 3}),
                json!({"id": c, "panel": l}),
                json!({"id": c, "voltage": "220 V", "demand_factor": 0}),
                json!({"id": c, "wires": {"hot": {"wire_type": "Cu PVC 70 °C", "section": 1e-9}}}),
                json!({"id": c, "wires": {"hot": {"wire_type": "Nope", "section": -1}, "neutral": 5}}),
                json!({"id": c, "delete": true, "add": [l]}),
                json!({"id": c, "delete": true}),
                json!({"devices": [a, l, o, b], "panel": b}),
                json!({"devices": [l], "panel": b, "voltage": "220 V", "poles": 3, "number": u32::MAX}),
                json!({"devices": [l, l], "panel": b, "name": "x".repeat(300)}),
                json!({"panel": b}),
                json!({"list": true}),
                json!({"id": b, "distribution": "nope"}),
                json!({"ids": [c], "by": [1000, 0]}),
            ];
        }
    }
    // A panel schedule of that board, after the circuit, and what is thrown at it and at the demand factors.
    let mut schedules: Vec<Value> = vec![
        json!({"class": "lighting", "factor": 1e300}),
        json!({"class": "lighting", "factor": 0}),
        json!({"class": "", "factor": 0.5}),
        json!({"class": "x".repeat(300), "factor": 0.5}),
        json!({"class": "lighting", "delete": true}),
    ];
    if let Some(b) = ids[0] {
        let v = base.execute("panel_schedule", &json!({"panel": b})).ok().and_then(|r| r["id"].as_u64());
        schedules.extend([
            json!({"panel": b, "template": "nope"}),
            json!({"panel": b, "scale": 1e300}),
            json!({"panel": b, "scale": 0}),
            json!({"panel": b, "notes": "x".repeat(5000)}),
            json!({"panel": b, "name": ""}),
            json!({"panel": ids[1], "name": "x"}),
            json!({"circuit": b, "description": "x"}),
        ]);
        if let Some(v) = v {
            let c = circuits.first().and_then(|c| c["id"].as_u64());
            schedules.extend([
                json!({"id": v, "slot": u32::MAX, "mark": "spare"}),
                json!({"id": v, "slot": 0, "mark": "space"}),
                json!({"id": v, "slot": 1, "mark": "spare", "poles": 255}),
                json!({"id": v, "slot": 1, "mark": 5}),
                json!({"id": v, "template": "list", "show_spare": "yes"}),
                json!({"id": v, "scale": 4, "phase_columns": false, "show_space": false}),
                json!({"id": v, "panel": ids[1]}),
                json!({"id": v, "circuit": c, "slot": u32::MAX}),
                json!({"id": v, "circuit": c, "phase": "Z"}),
                json!({"id": v, "circuit": c, "phase": 1e300}),
                json!({"id": v, "circuit": c, "breaker": 1e300}),
                json!({"id": v, "circuit": c, "demand_factor": -1}),
                json!({"id": v, "circuit": c, "description": "x".repeat(300)}),
                json!({"id": v, "circuit": b}),
                json!({"id": v, "circuit": c, "slot": 2, "mark": "space"}),
                json!({"id": b}),
                json!({"id": v}),
            ]);
        }
    }
    let hostile: Vec<Value> = hostile
        .into_iter()
        .chain(detailing.into_iter().map(|(_, p)| p))
        .chain(slopes)
        .chain(offsets)
        .chain(nested)
        .chain(grips)
        .chain(plots)
        .chain(scopes)
        .chain(marks)
        .chain(circuits)
        .chain(schedules)
        .collect();
    // A room with a floor and a ceiling of its own, last so that no id moves: one placed in the house and the starter room
    // type given both, and the payloads that name a room, its floor and its ceiling.
    let _ = base.execute("room", &json!({"point": [2000, 2000]}));
    let _ = base.execute("type", &json!({"category": "room", "name": "Standard", "floor": "Generic - 200mm", "ceiling": "Generic - 20mm"}));
    let finished = base.model.elements.iter().find_map(|(id, e)| match e {
        openarchistudio_core::model::Element::Room(r) => {
            Some((id, base.model.elements.id(r.floor.connected()?)?, base.model.elements.id(r.ceiling.connected()?)?))
        }
        _ => None,
    });
    let Some((room, floor, ceiling)) = finished else { panic!("the sweep's base has a room with a floor and a ceiling of its own") };
    let finishes = [
        json!({"id": room, "part": "floor", "action": "disconnect"}),
        json!({"id": room, "part": "ceiling", "action": "regenerate"}),
        json!({"id": room, "part": "wall", "action": []}),
        json!({"id": room, "action": "disconnect"}),
        json!({"id": floor, "part": "ceiling", "action": "disconnect"}),
        json!({"id": ceiling, "action": "disconnect"}),
        json!({"id": floor, "action": 1e300, "part": null}),
        json!({"id": floor, "offset": 1e300, "boundary": [[0, 0], [1, 0], [0, 0]]}),
        json!({"id": room, "floor": {"connected": ceiling}, "ceiling": "disconnected"}),
        json!({"id": room, "type": "No such", "floor": 5}),
        json!({"ids": [room, floor], "keep_finishes": "x"}),
        json!({"ids": [room], "keep_finishes": true}),
        json!({"ids": [floor, ceiling], "by": [1e8, 0]}),
        json!({"ids": [room, floor], "by": [5000, 0], "copy": true}),
        json!({"category": "room", "name": "Standard", "floor": null, "ceiling": 5}),
        json!({"category": "room", "name": "Standard", "floor": "Generic - 200mm", "floor_offset": 1e300, "ceiling_offset": -1e300}),
        json!({"category": "room", "name": "Standard", "floor": null, "ceiling": "Tile 600 x 600", "ceiling_offset": f64::MAX}),
        json!({"category": "room", "name": "", "floor": [], "ceiling": {}, "floor_offset": "x"}),
        json!({"category": "room", "name": "R", "floor": "Generic - 200mm", "ceiling": "Generic - 20mm", "ceiling_offset": -1e9}),
        json!({"point": [2000, 2000], "type": 5}),
        json!({"point": [2000, 2000], "type": "No such"}),
    ];
    // A sheet holding the plan, last so that no id moves, and the exports of it, of the plan and of the project.
    let _ = base.execute("sheet", &json!({"name": "Plans"}));
    let _ = base.execute("place", &json!({"sheet": "A101", "view": "Level 1"}));
    let exports = temp("sweep-exports");
    targeted.extend(crate::export_tests::sweep_payloads(&exports));
    targeted.extend(crate::survey_tests::sweep_payloads(&exports));
    // A clipboard of everything the base has, pasted every way (`clipboard_tests::sweep_payloads`).
    targeted.extend(crate::clipboard_tests::sweep_payloads(&mut base));
    // A beam armed after everything else, so that no id the payloads name moves, and the steel list's and cut plan's payloads.
    targeted.extend(crate::steel_tests::sweep_payloads(&mut base));
    // A structural column and floor to be counted, and the quantities command's and template's payloads.
    targeted.extend(crate::quantities_tests::sweep_payloads(&mut base));
    // A beam armed by `reinforce`, and `rebar_detail`'s payloads.
    targeted.extend(crate::rebar_detail_tests::sweep_payloads(&mut base));
    let hostile: Vec<Value> = hostile.into_iter().chain(finishes).collect();
    // Each command against each value, on a copy of the same session; the commands shared out between the cores. The session as it
    // stands is checked and drawn once: most values are refused or read something, and leave the very model they were given.
    let untouched = |base: &Session, s: &Session| std::sync::Arc::ptr_eq(&s.model, &base.model);
    assert_eq!(base.model.check(), Ok(()));
    draw_plans(&base.model);
    let cmds = commands();
    openarchistudio_test_support::for_each(cmds.len(), &|index| {
        let cmd = &cmds[index];
        if matches!(cmd.id, "open" | "save") {
            return;
        }
        for p in &hostile {
            // A picture as small as it comes, unless the value is about its size: drawing 1600 x 1000 px each time
            // took most of the sweep.
            let small = match p {
                Value::Object(o) if cmd.id == "render" && !o.contains_key("width") && !o.contains_key("height") => {
                    let mut o = o.clone();
                    o.extend([("width".into(), json!(16)), ("height".into(), json!(16))]);
                    Some(Value::Object(o))
                }
                _ => None,
            };
            let p = small.as_ref().unwrap_or(p);
            let mut s = base.clone();
            let made = s.execute(cmd.id, p).is_ok();
            if untouched(&base, &s) {
                continue;
            }
            assert_eq!(s.model.check(), Ok(()), "{} {p} left a broken model", cmd.id);
            // What a command made is drawn too (a revision cloud round a circle 1,000 km across once listed
            // 16 GB of scallops and aborted the plan, and nothing here drew it): the plans, sections and
            // elevations, as small as they come; a failed command changed nothing.
            if made && cmd.id != "render" {
                draw_plans(&s.model);
            }
        }
    });
    // A typed stair of two storeys, last so that no id moves, and the payloads aimed at it and at stairs along a path: made
    // after the sweep of every command, which drawing it after each would slow by a sixth.
    targeted.extend(crate::sweep_payloads::stairs(&mut base));
    // A shaped toposolid, last too, and the payloads aimed at it: its contours, its shape and its pattern frame.
    let ground = base
        .execute(
            "toposolid",
            &json!({"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "points": [[4000, 3000, 2000]], "interval": 500}),
        )
        .map_or(Value::Null, |r| r["id"].clone());
    targeted.extend([
        ("contours", json!({"id": ground})),
        ("add_point", json!({"id": ground, "at": [4000, 3000], "offset": 1e300})),
        ("add_point", json!({"id": ground, "at": [1e300, 0], "offset": 10})),
        ("add_split_line", json!({"id": ground, "a": [0, 0], "b": [f64::MAX, 6000]})),
        ("modify", json!({"id": ground, "interval": 1e-9})),
        ("modify", json!({"id": ground, "interval": -1, "offset": 1e300})),
        ("modify", json!({"id": ground, "pattern_origin": [1e300, 0], "pattern_angle": f64::MAX})),
        ("modify", json!({"id": ground, "boundary": [[0, 0], [1, 0]]})),
        ("modify", json!({"id": ground, "type": "Nope"})),
        ("reset_shape", json!({"id": ground})),
    ]);
    assert_eq!(base.model.check(), Ok(()));
    draw_plans(&base.model);
    for (cmd, p) in &targeted {
        let mut s = base.clone();
        let made = s.execute(cmd, p).is_ok();
        if untouched(&base, &s) {
            continue;
        }
        assert_eq!(s.model.check(), Ok(()), "{cmd} {p} left a broken model");
        if made {
            draw_plans(&s.model);
        }
    }
    let _ = std::fs::remove_dir_all(&exports);
    // An object's connectors, each field of one given every hostile value, on a starter object (placed in the base, if the
    // house has any) and on a new one; and far more connectors than an object may hold.
    let values = [
        json!(1e300),
        json!(-1e300),
        json!(f64::MAX),
        json!(u64::MAX),
        json!(-1),
        json!(0),
        json!(1.5),
        json!(null),
        json!(true),
        json!([]),
        json!([1, 2, 3, 4]),
        json!([1e300, "Nope", null]),
        json!({}),
        json!("Nope"),
        json!("1 / 0"),
        json!("(".repeat(10_000)),
        json!("x".repeat(100_000)),
    ];
    for name in ["Ceiling Luminaire", "Outlet", "Hostile"] {
        for field in ["kind", "system", "poles", "voltage", "load_va", "power_factor", "classification", "id", "guid"] {
            for v in &values {
                let mut connector = json!({"kind": "power", "system": "power-balanced", "voltage": 127, "load_va": 10});
                connector[field] = v.clone();
                let p = json!({"name": name, "category": "lighting", "types": {"A": {}}, "connectors": [connector]});
                let mut s = base.clone();
                let _ = s.execute("component", &json!({"object": "Outlet", "at": [500, 500]}));
                let made = s.execute("object", &p).is_ok();
                assert_eq!(s.model.check(), Ok(()), "object {p} left a broken model");
                if made {
                    draw_plans(&s.model);
                    let _ = s.execute("inspect", &json!({}));
                }
            }
        }
    }
    let many: Vec<Value> = (0..100_000).map(|_| json!({"kind": "switch", "system": "switch"})).collect();
    let mut s = base.clone();
    assert!(s.execute("object", &json!({"name": "Hostile", "types": {"A": {}}, "connectors": many})).is_err());
    assert_eq!(s.model.check(), Ok(()));
    // A form's sketch (F5): each field of an arc of it given every hostile value, a revolve's axis line too; and far more lines
    // than a sketch may hold.
    for field in ["start", "end", "turn", "centre", "radius", "axis", "id", "guid"] {
        for v in &values {
            let mut arc = json!({"start": [100, 0], "end": [0, 0], "turn": 90});
            arc[field] = v.clone();
            let sketch = json!([{"start": [0, 0], "end": [100, 0]}, arc, {"start": [200, 0], "end": [200, 10], "axis": true}]);
            let p = json!({"name": "Hostile", "types": {"A": {}}, "forms": [{"sketch": sketch, "to": 90}]});
            let mut s = base.clone();
            let made = s.execute("object", &p).is_ok();
            assert_eq!(s.model.check(), Ok(()), "object {p} left a broken model");
            if made {
                let _ = s.execute("component", &json!({"object": "Hostile", "at": [500, 500]}));
                draw_plans(&s.model);
            }
        }
    }
    let many: Vec<Value> = (0..20_000).map(|k| json!({"start": [k, 0], "end": [k + 1, 0]})).collect();
    let mut s = base.clone();
    assert!(s.execute("object", &json!({"name": "Hostile", "types": {"A": {}}, "forms": [{"sketch": many, "to": 1}]})).is_err());
    assert_eq!(s.model.check(), Ok(()));
}

/// Draws every level's plan and ceiling plan, and every section and elevation, at the smallest size, which builds all that
/// they hold.
fn draw_plans(m: &Model) {
    for (level, _) in m.levels() {
        for d in [openarchistudio_core::render::plan(m, level, 16, 16), openarchistudio_core::render::ceiling_plan(m, level, 16, 16)] {
            let _ = openarchistudio_core::render::png(&d);
        }
    }
    // (Not their pictures: the rasterizer is the plans' too, and a section's drawing costs a third as much without it.)
    let work = openarchistudio_core::render::SectionWork::new(m);
    for (id, _) in m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, openarchistudio_core::model::Element::Section(_) | openarchistudio_core::model::Element::Elevation(_)))
    {
        let _ = openarchistudio_core::render::section_with(
            m,
            &work,
            *id,
            openarchistudio_core::render::section_fit_with(m, &work, *id, 16, 16),
        );
    }
}
