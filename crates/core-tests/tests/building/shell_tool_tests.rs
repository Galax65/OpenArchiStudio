//! The shell as a tool like the wall: made, laid in layers, moved, cut, drawn, listed and written out through the commands
//! every front end drives. How its surface is built is tested in `shells/tests.rs`.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::{P2, contains};
use openarchistudio_core::graphics::Look;
use openarchistudio_core::model::{Element, Id};
use openarchistudio_core::render::{self, PAPER, Prim};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn fails(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.model.clone();
    let e = s.execute(id, &p).expect_err(&format!("{id} {p} should fail"));
    assert_eq!(*s.model, *before, "a refused {id} changes nothing");
    e
}

fn element(s: &mut Session, id: Id) -> Value {
    let all = run(s, "elements", json!({}));
    all["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap()
}

fn id(v: &Value) -> Id {
    v["id"].as_u64().unwrap_or_else(|| panic!("{v}"))
}

fn near(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 0.0051)
}

/// 200 mm in three layers, the reference surface's first.
fn layered(s: &mut Session) {
    let layers = json!([
        {"function": "finish", "material": "Gypsum Board", "thickness": 20},
        {"function": "structure", "material": "Concrete", "thickness": 150},
        {"function": "thermal", "material": "Insulation", "thickness": 30},
    ]);
    for name in ["Gypsum Board", "Concrete", "Insulation"] {
        if !s.model.materials.contains_key(name) {
            run(s, "material", json!({"name": name}));
        }
    }
    run(s, "type", json!({"category": "shell", "name": "Layered", "layers": layers}));
}

/// A deck of 4 by 3 m, its underside on the level: the profile runs along x, the body over it.
fn deck(s: &mut Session, more: Value) -> Id {
    let mut p = json!({"profile": {"points": [[0, 0], [4000, 0]]}, "sweep": {"kind": "extruded", "along": [0, 3000, 0]}});
    p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
    id(&run(s, "shell", p))
}

/// A barrel vault 4 m wide and 5 m long, half a circle over the level, its body outside.
fn vault(s: &mut Session, more: Value) -> Value {
    let mut p =
        json!({"profile": {"points": [[-2000, 0], [2000, 0]], "arcs": [-180]}, "sweep": {"kind": "extruded", "along": [0, 5000, 0]}});
    p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
    run(s, "shell", p)
}

#[test]
fn a_shell_is_extruded_revolved_or_ruled_and_says_what_it_measures() {
    let mut s = Session::new();
    let flat = deck(&mut s, json!({}));
    let e = element(&mut s, flat);
    assert_eq!(e["category"], "shell");
    assert!(near(&e["area_m2"], 12.) && near(&e["volume_m3"], 2.4) && near(&e["thickness"], 200.), "{e}");
    assert!(near(&e["bottom"], 0.) && near(&e["top"], 200.), "{e}");
    let v = vault(&mut s, json!({}));
    assert!(near(&v["area_m2"], std::f64::consts::PI * 2. * 5.), "an arc is measured as one, not by its panels: {v}");
    assert!(v["top"].as_f64().is_some_and(|t| (2200. ..2215.).contains(&t)), "{v}");
    let ring = run(
        &mut s,
        "shell",
        json!({"profile": {"points": [[1000, 0], [1000, 2000]]}, "sweep": {"kind": "revolved", "turn": 360}, "at": [9000, 0], "flip": true}),
    );
    assert!((ring["area_m2"].as_f64().unwrap() - std::f64::consts::TAU * 2.).abs() < 0.05, "{ring}");
    let ruled = json!({"kind": "ruled", "second": {"points": [[0, 1000], [4000, 0]]}, "sheet": {"at": [0, 3000, 0], "tilt": 90}});
    let twisted = run(&mut s, "shell", json!({"profile": {"points": [[0, 0], [4000, 1000]]}, "sweep": ruled, "at": [0, 9000]}));
    assert!(twisted["area_m2"].as_f64().is_some_and(|a| a > 12. && a < 13.), "{twisted}");
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn what_no_shell_can_be_is_refused_and_says_why() {
    let mut s = Session::new();
    let e = fails(&mut s, "shell", json!({}));
    assert!(e.contains("profile"), "{e}");
    let e = fails(&mut s, "shell", json!({"profile": {"points": [[0, 0]]}}));
    assert!(e.contains("profile"), "{e}");
    let e = fails(&mut s, "shell", json!({"profile": {"points": [[0, 0], [100, 0]], "arcs": [-180]}, "flip": true}));
    assert!(e.contains("thick"), "{e}");
    let id = deck(&mut s, json!({}));
    let e = fails(&mut s, "modify", json!({"id": id, "edge": "custom", "edge_angle": 4}));
    assert!(e.contains("edge angle"), "{e}");
    let e =
        fails(&mut s, "modify", json!({"id": id, "holes": [{"path": {"points": [[-10, -10], [9000, -10], [9000, 9000], [-10, 9000]]}}]}));
    assert!(e.contains("nothing"), "{e}");
}

#[test]
fn its_layers_are_solids_of_their_own_and_add_up() {
    let mut s = Session::new();
    layered(&mut s);
    let flat = deck(&mut s, json!({"type": "Layered"}));
    let Some(Element::Shell(sh)) = s.model.elements.get(flat) else { panic!() };
    let solids = sh.solids(&s.model);
    let spans: Vec<_> = solids.iter().map(|p| (p.layer, p.bottom.round(), p.top.round(), p.material.as_str())).collect();
    assert_eq!(spans, [(Some(0), 0., 20., "Gypsum Board"), (Some(1), 20., 170., "Concrete"), (Some(2), 170., 200., "Insulation")]);
    let t = run(&mut s, "takeoff", json!({"categories": ["shell"], "by": "layer"}));
    let concrete =
        t["rows"].as_array().unwrap().iter().find(|r| r.to_string().contains("Concrete")).cloned().unwrap_or_else(|| panic!("{t}"));
    assert!(concrete.to_string().contains("1.8"), "{concrete}");
    // Another type, another thickness; the profile stays where it is.
    run(&mut s, "modify", json!({"id": flat, "type": "Generic - 200mm"}));
    run(&mut s, "type", json!({"category": "shell", "name": "Generic - 200mm", "thickness": 300}));
    let e = element(&mut s, flat);
    assert!(near(&e["volume_m3"], 3.6) && near(&e["bottom"], 0.) && near(&e["top"], 300.), "{e}");
}

#[test]
fn an_outline_keeps_part_of_it_and_holes_go_through() {
    let mut s = Session::new();
    let flat = deck(&mut s, json!({}));
    let hole = json!([{"path": {"points": [[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]}}]);
    run(&mut s, "modify", json!({"id": flat, "holes": hole}));
    assert!(near(&element(&mut s, flat)["area_m2"], 11.));
    let outline = json!({"path": {"points": [[0, 0], [4000, 0], [0, 3000]]}});
    run(&mut s, "modify", json!({"id": flat, "outline": outline, "holes": []}));
    assert!(near(&element(&mut s, flat)["area_m2"], 6.));
    let of = s.model.elements.get(flat).and_then(|e| if let Element::Shell(x) = e { Some(x.outlines(&s.model)) } else { None }).unwrap();
    assert_eq!((of.len(), of[0].len()), (1, 3), "seen from above it is a triangle: {of:?}");
    // One upright plane cuts a vault's side: both its sides, the plane having no front.
    let side = json!([{"sheet": {"at": [0, 0, 0], "tilt": 90}, "path": {"points": [[-500, 500], [500, 500], [500, 4000], [-500, 4000]]}}]);
    let whole = vault(&mut s, json!({"at": [20000, 0]}));
    let cut = vault(&mut s, json!({"at": [20000, 9000], "holes": side}));
    let least = 2. * 2. * (0.25f64).asin() * 5.;
    let gone = whole["area_m2"].as_f64().unwrap() - cut["area_m2"].as_f64().unwrap();
    assert!((gone - least).abs() < 0.05, "{gone} against {least}");
}

#[test]
fn it_is_moved_turned_mirrored_and_copied_whole() {
    let mut s = Session::new();
    layered(&mut s);
    let v = vault(&mut s, json!({"type": "Layered", "at": [3000, 1000], "angle": 30, "roll": 10}));
    let (key, volume) = (id(&v), v["volume_m3"].as_f64().unwrap());
    let place = |s: &Session, key: Id| {
        let Some(Element::Shell(sh)) = s.model.elements.get(key) else { panic!() };
        let mut ps: Vec<_> =
            sh.solids(&s.model).iter().flat_map(|p| p.tris.iter().flatten().map(|q| q.map(|v| (v * 10.).round() as i64))).collect();
        ps.sort_unstable();
        ps.dedup();
        ps
    };
    let first = place(&s, key);
    run(&mut s, "move", json!({"ids": [key], "by": [1000, -500]}));
    run(&mut s, "move", json!({"ids": [key], "by": [-1000, 500]}));
    assert_eq!(place(&s, key), first);
    for _ in 0..4 {
        run(&mut s, "rotate", json!({"ids": [key], "about": [0, 0], "angle": 90}));
    }
    assert_eq!(place(&s, key).len(), first.len());
    let twin = run(&mut s, "mirror", json!({"ids": [key], "axis": [[0, 0], [0, 1000]], "copy": true}));
    let twin = twin["ids"].as_array().and_then(|a| a[0].as_u64()).unwrap_or_else(|| panic!("{twin}"));
    assert!((element(&mut s, twin)["volume_m3"].as_f64().unwrap() - volume).abs() < 0.0051);
    let mut image: Vec<_> = place(&s, key).into_iter().map(|[x, y, z]| [-x, y, z]).collect();
    image.sort_unstable();
    let got = place(&s, twin);
    let far = image.iter().zip(&got).flat_map(|(a, b)| (0..3).map(|i| (a[i] - b[i]).abs())).max();
    assert!(image.len() == got.len() && far.is_some_and(|d| d <= 2), "its mirror image, layer for layer: {far:?}");
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn what_cuts_it_lets_it_go_when_it_is_deleted() {
    let mut s = Session::new();
    let flat = deck(&mut s, json!({}));
    let block = id(&run(
        &mut s,
        "shell",
        json!({
            "profile": {"points": [[1000, -500], [2000, -500]]}, "sweep": {"kind": "extruded", "along": [0, 1000, 0]}, "at": [0, 1000], "type": "Generic - 200mm",
        }),
    ));
    run(&mut s, "type", json!({"category": "shell", "name": "Thick", "thickness": 1500}));
    run(&mut s, "modify", json!({"id": block, "type": "Thick"}));
    let r = run(&mut s, "modify", json!({"id": flat, "solid_cuts": [block]}));
    assert!(near(&r["volume_m3"], 2.2) && near(&r["area_m2"], 11.), "{r}");
    // Raised off its underside, the block leaves the surface it is drawn on whole.
    run(&mut s, "modify", json!({"id": block, "offset": 600}));
    let r = element(&mut s, flat);
    assert!(near(&r["volume_m3"], 2.3) && near(&r["area_m2"], 12.), "{r}");
    assert!(fails(&mut s, "modify", json!({"id": block, "solid_cuts": [flat]})).contains("cut"));
    run(&mut s, "delete", json!({"ids": [block]}));
    let r = element(&mut s, flat);
    assert!(near(&r["volume_m3"], 2.4) && r["solid_cuts"].as_array().is_none_or(Vec::is_empty), "{r}");
}

#[test]
fn walls_columns_floors_and_roofs_cut_it_and_it_cuts_an_object() {
    let mut s = Session::new();
    let flat = deck(&mut s, json!({"offset": 1000}));
    let square = json!([[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]);
    let cutters = [
        run(&mut s, "wall", json!({"points": [[1000, 1500], [2000, 1500]], "height": 3000}))["ids"][0].clone(),
        run(&mut s, "column", json!({"at": [1500, 1500], "height": 3000}))["id"].clone(),
        run(&mut s, "floor", json!({"boundary": square, "offset": 1100}))["id"].clone(),
        // A roof's offset counts from the top of its level, 3 m up.
        run(&mut s, "roof", json!({"boundary": square, "offset": -1900, "slope": 0, "overhang": 0}))["id"].clone(),
    ];
    for by in &cutters {
        let r = run(&mut s, "modify", json!({"id": flat, "solid_cuts": [by]}));
        let left = r["volume_m3"].as_f64().unwrap();
        assert!((2.0..2.399).contains(&left), "{by}: {r}");
    }
    run(&mut s, "modify", json!({"id": flat, "solid_cuts": []}));
    run(
        &mut s,
        "object",
        json!({"name": "Post", "types": {"A": {}},
        "forms": [{"profile": [[-250, -250], [250, -250], [250, 250], [-250, 250]], "to": 3000}]}),
    );
    let post = id(&run(&mut s, "component", json!({"object": "Post", "variant": "A", "at": [1250, 1250]})));
    let volume = |s: &Session| {
        use openarchistudio_core::component_geometry::Built;
        let Some(Element::Component(c)) = s.model.elements.get(post) else { return f64::NAN };
        let body = Built::body(c, &s.model, &Built::shape_key(c, &s.model)).unwrap();
        let part = |[a, b, c]: &[openarchistudio_core::view3d::P3; 3]| {
            openarchistudio_core::view3d::dot(*a, openarchistudio_core::view3d::cross(*b, *c)) / 6e9
        };
        body.iter().flat_map(|p| &p.tris).map(part).sum::<f64>()
    };
    assert!((volume(&s) - 0.75).abs() < 1e-6, "{}", volume(&s));
    run(&mut s, "modify", json!({"id": post, "solid_cuts": [flat]}));
    assert!((volume(&s) - 0.7).abs() < 1e-6, "{}", volume(&s));
}

#[test]
fn solid_operation_keeps_free_moves_out_of_the_cut_cache_but_follows_an_operator() {
    use openarchistudio_core::component_geometry::Built;
    use std::sync::Arc;
    let mut s = Session::new();
    let slab = deck(&mut s, json!({"offset":1000}));
    run(
        &mut s,
        "object",
        json!({"name":"Post","types":{"A":{}},"forms":[{"profile":[[-250,-250],[250,-250],[250,250],[-250,250]],"to":3000}]}),
    );
    let operator = id(&run(&mut s, "component", json!({"object":"Post","variant":"A","at":[1250,1250]})));
    let free = id(&run(&mut s, "component", json!({"object":"Post","variant":"A","at":[5000,5000]})));
    run(&mut s, "modify", json!({"id":slab,"solid_cuts":[operator]}));
    let body = |s: &Session| {
        let Some(Element::Shell(sh)) = s.model.elements.get(slab) else { panic!("missing shell") };
        Built::body(sh, &s.model, &sh.shape_key(&s.model)).unwrap()
    };
    let initial = body(&s);
    for _ in 0..3 {
        run(&mut s, "move", json!({"ids":[free],"by":[125,0]}));
        assert!(Arc::ptr_eq(&initial, &body(&s)));
    }
    let cut = s.model.volume(slab).unwrap();
    run(&mut s, "move", json!({"ids":[operator],"by":[6000,0]}));
    assert!(!Arc::ptr_eq(&initial, &body(&s)));
    assert!(s.model.volume(slab).unwrap() > cut);
    run(&mut s, "undo", json!({}));
    assert!((s.model.volume(slab).unwrap() - cut).abs() < 0.01);
    run(&mut s, "redo", json!({}));
    assert!(s.model.volume(slab).unwrap() > cut);
}

/// Every edit cut all of a project's cut bodies again: a few hundred railings of an imported one held a plan for twenty seconds
/// after a wall moved. A cut is made again only of another body, in another place or by other solids.
#[test]
fn the_model_wall_cuts_before_view_layers_and_after_undo() {
    use openarchistudio_core::component_geometry::Built;
    use openarchistudio_core::model::Model;
    use openarchistudio_core::view3d::solids_in;

    for layered in [false, true] {
        let mut s = Session::new();
        let deck = deck(&mut s, json!({"offset":1200}));
        let mut p = json!({"points":[[500,1400],[2300,1400],[2300,2250]], "height":3100});
        if layered {
            run(
                &mut s,
                "type",
                json!({"category":"wall","name":"Panel","layers":[{"function":"finish","thickness":30},{"function":"structure","thickness":180},{"function":"finish","thickness":10}]}),
            );
            p["type"] = json!("Panel");
        }
        let walls = run(&mut s, "wall", p)["ids"].clone();
        let wall = walls[0].as_u64().unwrap();
        run(&mut s, "modify", json!({"id":deck,"solid_cuts":[wall]}));
        let cut = |m: &Model| {
            let Some(Element::Shell(sh)) = m.elements.get(deck) else { panic!("deck removed") };
            Built::body(sh, m, &sh.shape_key(m)).unwrap()
        };
        let check = |m: &Model| {
            let expected = cut(m);
            let fresh = || {
                let mut copy = m.clone();
                copy.derived = Default::default();
                copy
            };
            assert_eq!(expected, cut(&fresh()));
            let mut copy = fresh();
            let layer = copy.project_layer(wall);
            let switches = copy.project_layers.catalogue.combinations.entry(5).or_default();
            switches.set_intersection_group(layer, 0);
            switches.hidden.insert(layer);
            let _ = copy.lookup();
            let index = copy.wall_index();
            let wall_only = [(wall, copy.elements.get(wall).unwrap())];
            let seen = |i: &openarchistudio_core::walls::Index| {
                solids_in(&copy, &wall_only, Some(i)).into_iter().map(|s| s.triangles()).collect::<Vec<_>>()
            };
            let private = (*index).clone().for_layers(5);
            assert_ne!(seen(&private), seen(&index));
            assert_eq!(cut(&copy), expected);
            // Change the model's joins without editing any element. The
            // operator and its targets have to reflect that change together.
            copy.project_layers.catalogue.combinations.entry(0).or_default().set_intersection_group(layer, 0);
            let changed = cut(&copy);
            copy.derived = Default::default();
            assert_eq!(changed, cut(&copy));
            assert_ne!(expected, changed);
            expected
        };
        let first = check(&s.model);
        run(&mut s, "move", json!({"ids":walls,"by":[170,130]}));
        assert_ne!(first, check(&s.model));
        run(&mut s, "undo", json!({}));
        assert_eq!(first, check(&s.model));
    }
}

#[test]
fn a_cut_body_is_kept_through_every_edit_that_leaves_what_it_is_cut_from() {
    use openarchistudio_core::component_geometry::Built;
    use std::sync::Arc;
    let mut s = Session::new();
    let slab = deck(&mut s, json!({"offset": 1000}));
    let wall = id(&json!({"id": run(&mut s, "wall", json!({"points": [[1000, 1500], [2000, 1500]], "height": 3000}))["ids"][0]}));
    let far = id(&json!({"id": run(&mut s, "wall", json!({"points": [[20000, 0], [26000, 0]], "height": 3000}))["ids"][0]}));
    run(&mut s, "modify", json!({"id": slab, "solid_cuts": [wall]}));
    let body = |s: &Session| {
        let Some(Element::Shell(sh)) = s.model.elements.get(slab) else { panic!("missing shell") };
        Built::body(sh, &s.model, &sh.shape_key(&s.model)).unwrap()
    };
    let first = body(&s);
    for (command, p) in [
        ("move", json!({"ids": [far], "by": [0, 250]})),
        ("wall", json!({"points": [[30000, 0], [36000, 0]]})),
        ("modify", json!({"id": far, "height": 2700})),
        ("undo", json!({})),
        ("delete", json!({"ids": [far]})),
        ("text", json!({"text": "Beside", "at": [9000, 0]})),
    ] {
        run(&mut s, command, p.clone());
        assert!(Arc::ptr_eq(&first, &body(&s)), "{command} {p}: cut again");
    }
    // What cuts it moved, or its own place changed: another cut, and back, the one kept.
    run(&mut s, "move", json!({"ids": [wall], "by": [300, 0]}));
    assert!(!Arc::ptr_eq(&first, &body(&s)) && first != body(&s));
    run(&mut s, "undo", json!({}));
    assert!(Arc::ptr_eq(&first, &body(&s)));
    run(&mut s, "move", json!({"ids": [slab], "by": [300, 0]}));
    assert!(first != body(&s));
}

#[test]
fn solid_operation_five_modes_keep_the_plan_and_update_visible_volume_without_the_operator() {
    use openarchistudio_core::view3d;
    let mut s = Session::new();
    let mut block = |name: &str, half: i32, from: i32, to: i32, x: i32| {
        run(
            &mut s,
            "object",
            json!({"name":name,"types":{"A":{}},"forms":[{"profile":[[-half,-half],[half,-half],[half,half],[-half,half]],"from":from,"to":to}]}),
        );
        id(&run(&mut s, "component", json!({"object":name,"variant":"A","at":[x,0]})))
    };
    let target = block("Base", 500, 0, 1000, 0);
    let cutter = block("Tool", 250, 200, 700, 500);
    let level = s.model.levels()[0].0;
    let plan = |s: &Session| render::rgba(&render::plan(&s.model, level, 600, 400), None).unwrap();
    let original = plan(&s);
    for (op, volume) in [("subtract", 0.9375), ("subtract_up", 0.9), ("subtract_down", 0.9125), ("intersect", 0.0625), ("union", 1.0625)] {
        run(
            &mut s,
            "solid_operation",
            json!({"action":"apply","targets":[target],"operators":[cutter],"operation":op,"surface":"operator"}),
        );
        let solids = view3d::solids_among_cancellable(&s.model, Some(&[target].into_iter().collect()), 0, &|| false).unwrap();
        assert!(solids.iter().all(|body| body.owner() == target));
        let tris: Vec<_> = solids.iter().flat_map(|body| body.triangles()).collect();
        let net = view3d::shell_measures(&tris, None).1 / 1e9;
        assert!((net - volume).abs() < 1e-6, "{op}: {net}");
        assert!((s.model.volume(target).unwrap() / 1e9 - volume).abs() < 1e-6);
        assert!(plan(&s) == original, "{op} changed the plan");
        run(&mut s, "solid_operation", json!({"action":"remove","targets":[target],"operators":[cutter]}));
    }
}

#[test]
fn solid_operation_floor_over_a_stair_has_an_opening_above_the_flight_in_the_scene() {
    use openarchistudio_core::view3d::{self, Scene};
    let mut s = Session::new();
    let floor = id(&run(&mut s, "floor", json!({"boundary":[[0,0],[6800,0],[6800,5100],[0,5100]],"offset":2700})));
    let stair = id(&run(&mut s, "stair", json!({"start":[1200,2400],"angle":0,"height":2700,"width":1200,"landings":[]})));
    let gross = s.model.volume(floor).unwrap();
    let before = s.model.clone();
    run(&mut s, "solid_operation", json!({"action":"apply","targets":[floor],"operators":[stair],"operation":"subtract_up"}));
    let faces = |id| crate_result(&s.model, id);
    fn crate_result(m: &openarchistudio_core::model::Model, id: Id) -> Vec<[view3d::P3; 3]> {
        openarchistudio_core::solid_operations::evaluate(m, id).unwrap().iter().flat_map(|x| x.triangles()).collect()
    }
    let net = s.model.volume(floor).unwrap();
    let (a, b) = (faces(floor), faces(stair));
    assert!(
        net < gross - 0.75e9 && net > gross - 1.1e9,
        "net {net} gross {gross}, {:?} {:?} stair volume {}, n={} {}",
        view3d::tri_box(&a),
        view3d::tri_box(&b),
        view3d::shell_measures(&b, None).1,
        a.len(),
        b.len()
    );
    let scene = Scene::new(&before).update(&before, &s.model);
    let tris = scene.tris_list().into_iter().filter(|t| t.owner == floor).map(|t| t.p).collect::<Vec<_>>();
    assert!((view3d::shell_measures(&tris, None).1 - net).abs() < 0.1);
    run(&mut s, "move", json!({"ids":[stair],"by":[9000,0]}));
    assert!((s.model.volume(floor).unwrap() - gross).abs() < 0.1);
}

#[test]
fn a_wall_goes_up_to_the_shell_over_it() {
    let mut s = Session::new();
    let w = run(&mut s, "wall", json!({"points": [[-1500, 2500], [1500, 2500]], "height": 4000}));
    let w = w["ids"][0].as_u64().unwrap();
    let v = id(&vault(&mut s, json!({})));
    run(&mut s, "modify", json!({"id": w, "attach_top": v, "trim_top": true}));
    let top = |s: &Session, x: f64| openarchistudio_core::view3d::tops_at(&s.model, P2(x, 2500.)).get(&w).copied().unwrap_or(f64::NAN);
    let (middle, side) = (top(&s, 0.), top(&s, 1400.));
    assert!((1990. ..2215.).contains(&middle), "{middle}");
    assert!((1400. ..1720.).contains(&side), "{side}");
    run(&mut s, "delete", json!({"ids": [v]}));
    assert!((top(&s, 0.) - 4000.).abs() < 1.);
}

/// What a drawing fills of `owner`, in the view's mm.
fn filled(d: &render::Drawing, owner: Id) -> Vec<Vec<P2>> {
    d.prims
        .iter()
        .zip(&d.owners)
        .filter(|(_, o)| **o == Some(owner))
        .flat_map(|(p, _)| match p {
            Prim::Fill { rings, color, .. } if *color != PAPER => rings.iter().map(|r| r.iter().map(|q| d.view.mm(*q)).collect()).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn a_plan_cuts_it_at_its_plane_and_a_section_shows_its_layers() {
    let mut s = Session::new();
    layered(&mut s);
    let v = id(&vault(&mut s, json!({"type": "Layered"})));
    let level = s.model.levels()[0].0;
    let plan = render::plan(&s.model, level, 1200, 900);
    let rings = filled(&plan, v);
    // Cut at 1200 mm the arc stands 1.6 m from its middle, and the layers over it out to 1.84 m.
    let cut = |x: f64| rings.iter().any(|r| contains(r, P2(x, 2500.)));
    assert!(cut(-1720.) && cut(1720.) && !cut(0.) && !cut(1500.) && !cut(1950.), "{rings:?}");
    // By its outlines only the plan leaves the cut out, and nothing but a shell shows so.
    run(&mut s, "layers", json!({"ids": [v], "symbol": {"display": "outlines"}}));
    let outlines = render::plan(&s.model, level, 1200, 900);
    assert!(filled(&outlines, v).is_empty() && outlines.owners.contains(&Some(v)));
    run(&mut s, "layers", json!({"ids": [v], "symbol": {"display": "projected"}}));
    assert_eq!(filled(&render::plan(&s.model, level, 1200, 900), v).len(), rings.len());
    assert!(s.execute("layers", &json!({"ids": [v], "symbol": {"display": "symbolic"}})).is_err());
    let wall = run(&mut s, "wall", json!({"points": [[9000, 0], [9000, 3000]]}))["ids"][0].clone();
    assert!(s.execute("layers", &json!({"ids": [wall], "symbol": {"display": "outlines"}})).is_err());
    let sec = run(&mut s, "section", json!({"start": [-4000, 2500], "end": [4000, 2500]}));
    let sec = sec["id"].as_u64().or_else(|| sec["ids"][0].as_u64()).unwrap();
    let view = render::section_fit(&s.model, sec, 1600, 1000);
    let d = render::section(&s.model, sec, view);
    let rings = filled(&d, v);
    let over = |z: f64| rings.iter().any(|r| contains(r, P2(4000., z)));
    assert!(over(2010.) && over(2100.) && over(2190.) && !over(1900.) && !over(2300.), "{rings:?}");
    // From where the layers meet on, a thin line of its own.
    let coarse = {
        run(&mut s, "detail", json!({"view": sec, "detail": "coarse"}));
        render::section(&s.model, sec, view).prims.len()
    };
    assert!(d.prims.len() > coarse, "{} against {coarse}", d.prims.len());
}

#[test]
fn it_is_hidden_painted_and_picked_as_a_category_of_its_own() {
    let mut s = Session::new();
    let v = id(&vault(&mut s, json!({})));
    let cam = openarchistudio_core::view3d::Camera {
        azimuth: -60.,
        elevation: 30.,
        scale: 0.08,
        target: [0., 2500., 1000.],
        width: 800,
        height: 600,
        lens: None,
    };
    let pick = |s: &Session| {
        let scene = openarchistudio_core::view3d::Scene::new(&s.model);
        let (x, y, _) = cam.project([0., 2500., 2205.]);
        scene.render_in(&cam, &[], &Look::of_3d(&s.model)).pick(x, y)
    };
    assert_eq!(pick(&s), Some(v));
    run(&mut s, "graphics", json!({"view": "{3D}", "hide": ["shell"]}));
    assert_eq!(pick(&s), None);
    run(&mut s, "material", json!({"name": "Tile"}));
    run(&mut s, "paint", json!({"id": v, "material": "Tile"}));
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn a_schedule_lists_it_and_ifc_writes_its_layers() {
    let mut s = Session::new();
    layered(&mut s);
    deck(&mut s, json!({"type": "Layered"}));
    let r = run(&mut s, "schedule", json!({"category": "shell", "fields": ["Type", "Area", "Volume", "Thickness"], "name": "Shells"}));
    let key = r["id"].as_u64().unwrap_or_else(|| panic!("{r}"));
    let t = openarchistudio_core::schedule::table(
        &s.model,
        s.model.elements.get(key).and_then(|e| if let Element::Schedule(x) = e { Some(x) } else { None }).unwrap(),
    )
    .unwrap();
    let text = format!("{:?}", t.rows);
    assert!(text.contains("Layered") && text.contains("12") && text.contains("2.4") && text.contains("200"), "{text}");
    let ifc = openarchistudio_core::ifc::export(&s.model);
    let line = ifc.lines().find(|l| l.contains("IFCBUILDINGELEMENTPROXY(")).unwrap_or_else(|| panic!("no shell"));
    assert!(line.contains("'Shell'") && line.contains("Layered"), "{line}");
    for name in ["Gypsum Board", "Concrete", "Insulation"] {
        assert!(ifc.contains(&format!("IFCMATERIAL('{name}'")), "{name}");
    }
    assert!(ifc.contains("Qto_BuildingElementProxyQuantities"));
}

#[test]
fn a_file_keeps_it_with_its_type() {
    let mut s = Session::new();
    layered(&mut s);
    let v = id(&vault(&mut s, json!({"type": "Layered", "segments": 36, "edge": "vertical"})));
    let text = serde_json::to_string(&*s.model).unwrap();
    let back: openarchistudio_core::model::Model = serde_json::from_str(&text).unwrap();
    assert_eq!(back.elements.get(v), s.model.elements.get(v));
    assert_eq!(back.types.shell, s.model.types.shell);
    assert!(fails(&mut s, "delete_type", json!({"category": "shell", "type": "Layered"})).contains("Layered"));
}

#[test]
fn its_boundary_is_drawn_in_plan_with_its_openings() {
    let mut s = Session::new();
    let v = id(&vault(&mut s, json!({"at": [3000, 1000], "angle": 30})));
    let whole = element(&mut s, v)["area_m2"].as_f64().unwrap();
    let now = run(&mut s, "edit_boundary", json!({"id": v}))["sketch"].clone();
    assert_eq!(now.as_array().map(Vec::len), Some(4), "its own edge from above: {now}");
    let of = |s: &Session| if let Some(Element::Shell(sh)) = s.model.elements.get(v) { sh.clone() } else { panic!() };
    run(&mut s, "edit_boundary", json!({"id": v, "sketch": now}));
    assert!(of(&s).outline.is_none() && of(&s).holes.is_empty(), "its own edge is no outline");
    // A round opening of 400 mm radius at the top, two and a half metres along.
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let middle = [3000. - 2500. * sin, 1000. + 2500. * cos];
    let mut lines = now.as_array().unwrap().clone();
    lines.push(json!({"centre": middle, "radius": 400}));
    let r = run(&mut s, "edit_boundary", json!({"id": v, "sketch": lines}));
    assert!(of(&s).outline.is_none() && of(&s).holes.len() == 1, "{r}");
    let gone = whole - r["area_m2"].as_f64().unwrap();
    assert!((0.48..0.53).contains(&gone), "{gone}");
    let again = run(&mut s, "edit_boundary", json!({"id": v}))["sketch"].clone();
    assert!(again.as_array().is_some_and(|a| a.len() > 5), "the opening is among its lines: {again}");
    // Half of it, an arc for one side.
    let lines = json!([[[3000, 1000], [3000, 4000]], [[3000, 4000], [1200, 1500], [2000, 3000]], [[1200, 1500], [3000, 1000]]]);
    let r = run(&mut s, "edit_boundary", json!({"id": v, "sketch": lines}));
    let kept = of(&s).outline.clone().unwrap_or_else(|| panic!("{r}"));
    assert!(kept.path.points.len() == 3 && kept.path.arcs.iter().any(|a| *a != 0.), "its arc stays one: {kept:?}");
    assert!(of(&s).holes.is_empty() && r["area_m2"].as_f64().unwrap() < whole / 3., "{r}");
    fails(&mut s, "edit_boundary", json!({"id": v, "sketch": [[[0, 0], [1000, 0]]]}));
}

#[test]
fn the_tools_clicks_make_each_kind() {
    use openarchistudio_core::shells::tool::{Drawn, Method, Shape};
    let mut s = Session::new();
    let mut made = |d: Drawn, clicks: &[P2]| {
        assert_eq!(clicks.len(), d.method.clicks());
        assert!(d.shell(&clicks[1..]).is_err(), "too few");
        let r = run(
            &mut s,
            "shell",
            serde_json::to_value(d.shell(clicks).unwrap())
                .map(|mut v| {
                    v.as_object_mut().unwrap().retain(|k, _| k != "level" && k != "type");
                    v
                })
                .unwrap(),
        );
        let area = r["area_m2"].as_f64().unwrap();
        (area, r["top"].as_f64().unwrap())
    };
    let arched = Drawn { method: Method::Extruded, shape: Shape::Arched, rise: 2000., turn: 360. };
    let (area, top) = made(arched, &[P2(1000., 1000.), P2(1000., 5000.), P2(4000., 9000.)]);
    assert!((area - std::f64::consts::PI * 6.).abs() < 0.01 && (2195. ..2215.).contains(&top), "{area} {top}");
    let (area, top) = made(Drawn { shape: Shape::Slanted, rise: 3000., ..arched }, &[P2(0., 0.), P2(4000., 0.), P2(1000., -2000.)]);
    assert!((area - 10.).abs() < 0.01 && (3000. ..3260.).contains(&top), "{area} {top}");
    let (area, top) = made(Drawn { shape: Shape::Flat, rise: 0., ..arched }, &[P2(0., 0.), P2(4000., 0.), P2(1000., 2000.)]);
    assert!((area - 8.).abs() < 0.01 && (top - 200.).abs() < 1., "{area} {top}");
    let dome = Drawn { method: Method::Revolved, ..arched };
    let (area, top) = made(dome, &[P2(20000., 0.), P2(22000., 0.)]);
    assert!((area - std::f64::consts::TAU * 4.).abs() < 0.2 && (2180. ..2215.).contains(&top), "{area} {top}");
    let (area, _) = made(Drawn { shape: Shape::Slanted, turn: 90., ..dome }, &[P2(20000., 0.), P2(22000., 0.)]);
    assert!((area - std::f64::consts::FRAC_PI_4 * 2. * 8f64.sqrt()).abs() < 0.05, "{area}");
    // Clicked round about: a sheet that rises on one side along one line, on the other along the other.
    let ruled = Drawn { method: Method::Ruled, shape: Shape::Slanted, rise: 1000., turn: 0. };
    let (area, top) = made(ruled, &[P2(0., 20000.), P2(4000., 20000.), P2(4000., 23000.), P2(0., 23000.)]);
    assert!((12. ..13.).contains(&area) && (1000. ..1260.).contains(&top), "{area} {top}");
    for bad in [Drawn { rise: 0., ..arched }, Drawn { rise: f64::NAN, ..arched }] {
        assert!(bad.shell(&[P2(0., 0.), P2(4000., 0.), P2(1000., 2000.)]).is_err());
    }
    assert!(arched.shell(&[P2(0., 0.), P2(4000., 0.), P2(1000., 0.)]).is_err(), "swept nowhere");
}

#[test]
fn its_profile_is_drawn_again_on_its_own_plane() {
    let mut s = Session::new();
    let v = id(&vault(&mut s, json!({"at": [3000, 1000], "angle": 30, "roll": 15, "tilt": 5})));
    let Some(Element::Shell(sh)) = s.model.elements.get(v).cloned() else { panic!() };
    let lines = sh.profile_lines(&s.model);
    assert_eq!(lines.len(), 1);
    let back = sh.profile_drawn(&s.model, &lines).unwrap();
    assert!(back.points.iter().zip(&sh.profile.points).all(|(a, b)| a.dist(*b) < 1e-6) && (back.arcs[0] + 180.).abs() < 1e-6, "{back:?}");
    // Drawn from the other end it is the same line, its body on the same side.
    let turned: Vec<_> = lines.iter().map(|l| openarchistudio_core::sketch::SketchLine::from(l.curve.reversed())).collect();
    let back = sh.profile_drawn(&s.model, &turned).unwrap();
    assert!(back.points[0].dist(sh.profile.points[0]) < 1e-6 && (back.arcs[0] + 180.).abs() < 1e-6, "{back:?}");
    let gap = [
        openarchistudio_core::sketch::SketchLine::new(P2(0., 0.), P2(1000., 0.)),
        openarchistudio_core::sketch::SketchLine::new(P2(1100., 0.), P2(2000., 0.)),
    ];
    assert!(sh.profile_drawn(&s.model, &gap).is_err() && sh.profile_drawn(&s.model, &[]).is_err());
}

/// Shells made, moved, cut, retyped and deleted at random beside a wall and a slab: in tests every command is checked by what
/// it changed and whole, and a plan is drawn from the lookup and from every element, so a cache that misses a shell shows.
#[test]
fn random_edits_of_shells_check_and_draw_the_same_by_what_changed_as_whole() {
    let mut s = Session::new();
    layered(&mut s);
    run(&mut s, "wall", json!({"points": [[0, 0], [9000, 0]]}));
    let level = s.model.levels()[0].0;
    let mut dice = openarchistudio_core::testing::random::Dice(0x5e11_5e11_5e11_0182);
    let (mut done, mut refused) = (0, 0);
    for n in 0..60 {
        let shells: Vec<Id> = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Shell(_))).map(|(id, _)| *id).collect();
        let one = |dice: &mut openarchistudio_core::testing::random::Dice| shells.get(dice.below(shells.len())).copied();
        let (cmd, p) = match dice.below(9) {
            0 | 1 => (
                "shell",
                json!({"profile": {"points": [[0, 0], [2000 + dice.mm(1500), dice.mm(900)]], "arcs": [dice.mm(120)]},
                "sweep": {"kind": "extruded", "along": [0, 3000 + dice.mm(2000), 0]}, "at": [dice.mm(6000), dice.mm(6000)], "type": "Layered"}),
            ),
            2 => ("move", json!({"ids": [one(&mut dice)], "by": [dice.mm(2000), dice.mm(2000)]})),
            3 => ("rotate", json!({"ids": [one(&mut dice)], "about": [0, 0], "angle": dice.mm(90)})),
            4 => ("mirror", json!({"ids": [one(&mut dice)], "axis": [[0, 0], [dice.mm(900), 1000]]})),
            5 => ("modify", json!({"id": one(&mut dice), "solid_cuts": [one(&mut dice)]})),
            6 => (
                "modify",
                json!({"id": one(&mut dice), "type": if dice.below(2) == 0 { "Layered" } else { "Generic - 200mm" }, "tilt": dice.mm(40)}),
            ),
            7 => ("type", json!({"category": "shell", "name": "Generic - 200mm", "thickness": 150 + dice.below(100)})),
            _ => (["undo", "redo", "delete"][dice.below(3)], json!({})),
        };
        let p = if cmd == "delete" { json!({"ids": [one(&mut dice)]}) } else { p };
        if s.execute(cmd, &p).is_ok() {
            done += 1
        } else {
            refused += 1
        }
        if n % 6 == 5 {
            render::plan(&s.model, level, 400, 300);
        }
    }
    assert!(done > 25 && refused > 0, "{done} done, {refused} refused");
    assert_eq!(s.model.check(), Ok(()));
    assert!(s.model.library_in_step());
}
