//! Morphs through the commands every front end drives: made, edited by their faces, edges and points, made of other elements,
//! cut, drawn, listed and written out. How a body's geometry is edited is tested in `polyhedron/tests.rs`.

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Id;
use openarchistudio_core::model::Morph;
use openarchistudio_core::render;
use openarchistudio_core::render::Prim;
use serde_json::Value;
use serde_json::json;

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
    all["elements"].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap_or_else(|| panic!("no element {id}"))
}

fn id(v: &Value) -> Id {
    v["id"].as_u64().unwrap_or_else(|| panic!("{v}"))
}

fn near(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 0.0051)
}

fn morph(s: &Session, id: Id) -> &Morph {
    s.model.morph(id).unwrap_or_else(|| panic!("{id} is no morph"))
}

/// A block 2 by 1 m, 1 m high, its corner at 1000, 1000.
fn block(s: &mut Session, more: Value) -> Id {
    let mut p = json!({"boundary": [[1000, 1000], [3000, 1000], [3000, 2000], [1000, 2000]], "height": 1000});
    p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
    id(&run(s, "morph", p))
}

/// The face of `id` that looks `way`, by its number.
fn face(s: &mut Session, id: Id, way: [f64; 3]) -> u64 {
    let body = run(s, "morph_body", json!({"id": id}));
    let looks = |f: &Value| (0..3).all(|k| (f["normal"][k].as_f64().unwrap() - way[k]).abs() < 1e-3);
    body["faces"].as_array().unwrap().iter().position(looks).unwrap_or_else(|| panic!("no face looks {way:?}: {body}")) as u64
}

fn plan(s: &Session) -> render::Drawing {
    let level = s.model.levels()[0].0;
    let view = render::plan_fit(&s.model, level, 800, 800, false);
    render::draw(&s.model, level, view)
}

/// The lines of `id` in the lowest plan, each with whether it is dashed.
fn lines(s: &Session, id: Id) -> Vec<bool> {
    let d = plan(s);
    let of = |(p, owner): (&Prim, &Option<Id>)| match p {
        Prim::Line { dash, .. } if *owner == Some(id) => Some(dash.is_some()),
        _ => None,
    };
    d.prims.iter().zip(&d.owners).filter_map(of).collect()
}

#[test]
fn a_morph_is_made_of_an_outline_a_profile_a_body_or_triangles() {
    let mut s = Session::new();
    let made = run(&mut s, "morph", json!({"boundary": [[0, 0], [2000, 0], [2000, 1000], [0, 1000]], "height": 1000}));
    assert!(near(&made["volume_m3"], 2.) && near(&made["area_m2"], 10.) && made["solid"] == true, "{made}");
    assert_eq!((&made["faces"], &made["edges"], &made["points"]), (&json!(6), &json!(12), &json!(8)), "{made}");
    assert!(near(&made["bottom"], 0.) && near(&made["top"], 1000.));
    let flat = run(&mut s, "morph", json!({"boundary": [[0, 0], [2000, 0], [2000, 1000], [0, 1000]], "offset": 500}));
    assert!(flat["solid"] == false && near(&flat["area_m2"], 2.) && near(&flat["volume_m3"], 0.), "a face is a skin: {flat}");
    let round = run(&mut s, "morph", json!({"profile": [[0, 0], [500, 0], [500, 1000], [0, 1000]], "at": [5000, 0], "segments": 72}));
    assert!((round["volume_m3"].as_f64().unwrap() - std::f64::consts::PI / 4.).abs() < 0.003, "{round}");
    let body = json!({"points": [[0,0,0],[1000,0,0],[0,1000,0],[0,0,1000]],
        "faces": [{"ring": [0,2,1]}, {"ring": [0,1,3]}, {"ring": [1,2,3]}, {"ring": [2,0,3]}]});
    let given = run(&mut s, "morph", json!({"body": body, "at": [8000, 0]}));
    assert!(given["solid"] == true && near(&given["volume_m3"], 0.17), "{given}");
    let tris = json!([[[0, 0, 0], [1000, 0, 0], [1000, 1000, 0]], [[0, 0, 0], [1000, 1000, 0], [0, 1000, 0]]]);
    let mesh = run(&mut s, "morph", json!({"triangles": tris}));
    assert_eq!(mesh["faces"], 1, "triangles in one plane are one face: {mesh}");
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn what_no_morph_can_be_is_refused_and_says_why() {
    let mut s = Session::new();
    assert!(fails(&mut s, "morph", json!({})).contains("boundary"));
    assert!(fails(&mut s, "morph", json!({"boundary": [[0, 0], [10, 0]]})).contains("three points"));
    assert!(fails(&mut s, "morph", json!({"body": {"points": [[0, 0, 0]], "faces": [{"ring": [0, 1, 2]}]}})).contains("point"));
    let e = fails(&mut s, "morph", json!({"boundary": [[0, 0], [10, 0], [10, 10]], "material": "Unobtainium"}));
    assert!(e.contains("Unobtainium"), "{e}");
    let id = block(&mut s, json!({}));
    assert!(fails(&mut s, "edit_morph", json!({"id": id, "action": "push", "face": 99, "by": 10})).contains("face"));
    assert!(fails(&mut s, "edit_morph", json!({"id": id, "action": "melt"})).contains("one of"));
    assert!(fails(&mut s, "edit_morph", json!({"id": id, "action": "push", "face": 0, "by": 10, "depth": 1})).contains("depth"));
}

#[test]
fn its_faces_edges_and_points_are_edited() {
    let mut s = Session::new();
    // Turned, so what is said in the model isn't what is held in its own axes.
    let id = block(&mut s, json!({"angle": 90}));
    let edit = |s: &mut Session, action: &str, more: Value| {
        let mut p = json!({"id": id, "action": action});
        p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        run(s, "edit_morph", p)
    };
    let top = face(&mut s, id, [0., 0., 1.]);
    let up = edit(&mut s, "push", json!({"face": top, "by": 500}));
    assert!(near(&up["volume_m3"], 3.) && near(&up["top"], 1500.), "{up}");
    let east = face(&mut s, id, [1., 0., 0.]);
    let moved = edit(&mut s, "move", json!({"faces": [east], "by": [1000, 0, 0]}));
    assert!(near(&moved["volume_m3"], 4.5), "{moved}");
    let spread: Vec<P2> = morph(&s, id).outlines(&s.model).concat();
    assert!(spread.iter().any(|p| p.dist(P2(4000., 1000.)) < 0.01), "it went east in the model: {spread:?}");
    // One upright corner rounded.
    let body = run(&mut s, "morph_body", json!({"id": id}));
    let at = |i: &Value| body["points"][i.as_u64().unwrap() as usize].clone();
    let corner = body["edges"].as_array().unwrap().iter().map(|e| &e["points"]).find(|e| {
        let (a, b) = (at(&e[0]), at(&e[1]));
        a[0] == 1000. && a[1] == 1000. && b[0] == 1000. && b[1] == 1000.
    });
    let corner = corner.cloned().unwrap_or_else(|| panic!("{body}"));
    let round = edit(&mut s, "fillet", json!({"edges": [corner], "by": 200, "segments": 8}));
    let gone = 0.2 * 0.2 * (1. - std::f64::consts::PI / 4.) * 1.5;
    assert!((round["volume_m3"].as_f64().unwrap() - (4.5 - gone)).abs() < 0.011, "{round}");
    let body = run(&mut s, "morph_body", json!({"id": id}));
    assert!(body["edges"].as_array().unwrap().iter().any(|e| e["kind"] == "soft"), "its panels run into each other");
    let hard = edit(&mut s, "edges", json!({"kind": "hard"}));
    assert_eq!(hard["edges"], round["edges"]);
    let half = edit(&mut s, "stretch", json!({"at": [1000, 1000, 0], "scale": [1, 1, 0.5]}));
    assert!(near(&half["top"], 750.), "{half}");
    run(&mut s, "undo", json!({}));
    assert!(near(&element(&mut s, id)["top"], 1500.));
    let top = face(&mut s, id, [0., 0., 1.]);
    let open = edit(&mut s, "remove", json!({"faces": [top]}));
    assert!(open["solid"] == false && near(&open["volume_m3"], 0.), "{open}");
    let shut = edit(&mut s, "solidify", json!({}));
    assert!(shut["solid"] == true && shut["covered"] == 1, "{shut}");
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn other_elements_are_made_into_morphs_and_combined() {
    let mut s = Session::new();
    let wall =
        run(&mut s, "wall", json!({"points": [[0, 0], [4000, 0]], "height": 3000, "type": "Exterior - 300mm"}))["ids"][0].as_u64().unwrap();
    let volume = element(&mut s, wall)["volume_m3"].as_f64().unwrap();
    run(&mut s, "window", json!({"at": [2000, 0]}));
    let holed = element(&mut s, wall)["volume_m3"].as_f64().unwrap();
    assert!(holed < volume);
    let made = run(&mut s, "morph_from", json!({"ids": [wall]}))["ids"][0].as_u64().unwrap();
    assert!(s.model.elements.get(wall).is_none(), "the wall is a morph now");
    let e = element(&mut s, made);
    assert!(e["solid"] == true && (e["volume_m3"].as_f64().unwrap() - holed).abs() < 0.02, "{e} against {holed}");
    assert!(!e["material"].as_str().unwrap().is_empty(), "{e}");
    let (a, b) = (block(&mut s, json!({"at": [10_000, 0], "boundary": [[10_000, 0], [11_000, 0], [11_000, 1000], [10_000, 1000]]})), {
        block(&mut s, json!({"boundary": [[10_500, 0], [11_500, 0], [11_500, 1000], [10_500, 1000]], "angle": 30}))
    });
    let one = run(&mut s, "edit_morph", json!({"id": a, "action": "combine", "with": [b], "keep": true}));
    assert!(near(&one["volume_m3"], 1.5) && one["faces"] == 6, "{one}");
    run(&mut s, "undo", json!({}));
    let less = run(&mut s, "edit_morph", json!({"id": a, "action": "combine", "with": [b], "operation": "subtract"}));
    assert!(near(&less["volume_m3"], 0.5) && s.model.elements.get(b).is_none(), "{less}");
    assert!(fails(&mut s, "edit_morph", json!({"id": a, "action": "combine", "with": [a]})).contains("itself"));
}

#[test]
fn it_is_cut_by_others_and_cuts_them() {
    let mut s = Session::new();
    let a = block(&mut s, json!({}));
    let b = block(&mut s, json!({"boundary": [[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]], "height": 500}));
    run(&mut s, "modify", json!({"id": a, "solid_cuts": [b]}));
    let of = |s: &mut Session| element(s, a)["volume_m3"].clone();
    assert!(near(&of(&mut s), 1.5));
    run(&mut s, "delete", json!({"ids": [b]}));
    assert!(near(&of(&mut s), 2.), "what cut it is gone, and the cut with it");
    let floor = run(&mut s, "floor", json!({"boundary": [[0, 0], [5000, 0], [5000, 5000], [0, 5000]], "offset": 100}));
    let floor = floor["id"].as_u64().unwrap();
    let volume = |s: &mut Session| element(s, floor);
    let before = volume(&mut s);
    run(&mut s, "solid_operation", json!({"action": "apply", "targets": [floor], "operators": [a], "operation": "subtract"}));
    let after = volume(&mut s);
    assert_ne!(before["volume_m3"], after["volume_m3"], "{before} {after}");
}

#[test]
fn it_moves_turns_mirrors_and_scales_whole() {
    let mut s = Session::new();
    let id = block(&mut s, json!({}));
    let top = face(&mut s, id, [0., 0., 1.]);
    // Leaning, so a mirror image isn't itself.
    run(&mut s, "edit_morph", json!({"id": id, "action": "move", "faces": [top], "by": [500, 0, 0]}));
    run(&mut s, "move", json!({"ids": [id], "by": [1000, 0]}));
    run(&mut s, "rotate", json!({"ids": [id], "about": [2000, 1000], "angle": 90}));
    let m = morph(&s, id);
    assert!(m.at.dist(P2(2000., 1000.)) < 1e-6 && (m.angle - 90.).abs() < 1e-9, "{:?} {}", m.at, m.angle);
    run(&mut s, "mirror", json!({"ids": [id], "axis": [[0, 0], [1000, 0]], "copy": false}));
    let body = run(&mut s, "morph_body", json!({"id": id}));
    let low = body["points"].as_array().unwrap().iter().map(|p| p[1].as_f64().unwrap()).fold(f64::MAX, f64::min);
    assert!((low + 3500.).abs() < 0.01 && body["solid"] == true, "{body}");
    assert!(near(&element(&mut s, id)["volume_m3"], 2.));
    // Scale works in plan: twice as wide each way, as high as it was, its origin twice as far from the point that stays.
    let at = morph(&s, id).at;
    run(&mut s, "scale_elements", json!({"ids": [id], "about": [0, 0], "factor": 2}));
    assert!(near(&element(&mut s, id)["volume_m3"], 8.) && morph(&s, id).at.dist(at * 2.) < 1e-6);
    run(&mut s, "scale_elements", json!({"ids": [id], "about": [0, 0], "factor": 0.5}));
    let copy = run(&mut s, "copy", json!({"ids": [id], "by": [5000, 0]}));
    assert_eq!(copy["ids"].as_array().map(Vec::len), Some(1), "{copy}");
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn a_plan_shows_it_cut_from_above_and_overhead_as_it_is_set() {
    let mut s = Session::new();
    let low = block(&mut s, json!({}));
    let solid = |l: &[bool]| l.iter().filter(|dashed| !**dashed).count();
    assert_eq!(lines(&s, low), [false; 4], "under the cut its upper edges are seen, and hide the lower");
    let show = |s: &mut Session, display: &str| {
        run(s, "layers", json!({"ids": [low], "symbol": {"display": display}}));
        lines(s, low)
    };
    // Through the cut, part of it is overhead: a step narrower than what is under it.
    run(&mut s, "edit_morph", json!({"id": low, "action": "stretch", "at": [1000, 1000, 0], "scale": [1, 1, 3]}));
    let top = face(&mut s, low, [0., 0., 1.]);
    run(&mut s, "edit_morph", json!({"id": low, "action": "offset", "face": top, "by": -200}));
    let both = lines(&s, low);
    assert!(both.iter().any(|d| *d) && solid(&both) > 0, "{both:?}");
    let projected = show(&mut s, "projected");
    assert!(projected.iter().all(|d| !d) && !projected.is_empty());
    let cut = show(&mut s, "cut");
    assert!(cut.iter().all(|d| !d) && cut.len() < projected.len(), "{cut:?} {projected:?}");
    assert!(show(&mut s, "outlines").iter().all(|d| !d));
    assert!(show(&mut s, "overhead").iter().all(|d| *d));
    let e = fails(&mut s, "layers", json!({"ids": [low], "symbol": {"display": "symbolic"}}));
    assert!(e.contains("morph"), "{e}");
}

#[test]
fn a_section_cuts_it_whole_whatever_its_faces_show() {
    let mut s = Session::new();
    run(&mut s, "material", json!({"name": "Red", "color": [200, 0, 0]}));
    let id = block(&mut s, json!({}));
    let top = face(&mut s, id, [0., 0., 1.]);
    run(&mut s, "edit_morph", json!({"id": id, "action": "finish", "faces": [top], "material": "Red"}));
    let shown: Vec<String> = morph(&s, id).solids(&s.model).into_iter().map(|p| p.material).collect();
    assert_eq!(shown.len(), 2, "{shown:?}");
    let section = run(&mut s, "section", json!({"start": [0, 1500], "end": [5000, 1500]}));
    let section = section["id"].as_u64().unwrap();
    let view = render::section_fit(&s.model, section, 600, 400);
    let d = render::section(&s.model, section, view);
    let filled = d.prims.iter().zip(&d.owners).any(|(p, _)| matches!(p, Prim::Fill { .. }));
    assert!(filled, "its cut is filled");
    let whole = morph(&s, id).cut_at(&s.model, 500.);
    assert_eq!((whole.rings.len(), whole.lines.len()), (1, 0));
    // Its 3D: a face of its own finish is of it still.
    let solids = openarchistudio_core::view3d::solids_in(&s.model, &[(id, s.model.elements.get(id).unwrap())], None);
    assert!(solids.iter().all(|x| x.owner() == id) && solids.len() == 2);
}

#[test]
fn freeform_inventory_leaves_height_blank_and_requires_a_closed_boundary_for_volume() {
    for open in [false, true] {
        let mut s = Session::new();
        let mut points = vec![[0, 0, 0], [1000, 0, 0], [0, 1000, 0], [0, 0, 1000]];
        let mut faces = vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        if open {
            // A separate triangular sheet on the same morph.
            points.extend([[2000, 0, 2000], [3000, 0, 2000], [2000, 1000, 2000]]);
            faces.push([4, 5, 6]);
        }
        let faces = faces.into_iter().map(|ring| json!({"ring":ring})).collect::<Vec<_>>();
        let made = run(&mut s, "morph", json!({"body":{"points":points, "faces":faces}}));
        assert_eq!(made["solid"], !open);
        assert!(near(&made["volume_m3"], 1. / 6.), "the geometric volume of the tetrahedron remains available");
        assert!(near(&made["top"], if open { 2000. } else { 1000. }));
        let fields = ["Category", "Height", "Surface Area", "Net Volume", "Freeform Surface Area", "Freeform Volume"];
        let table = run(&mut s, "schedule", json!({"name":"Bodies", "category":"inventory", "fields":fields}));
        let row = &table["rows"][0];
        assert_eq!(row[0], "Freeform");
        assert!(row[1].is_null(), "{row}");
        assert!(near(&row[2], 1.5 + 3f64.sqrt() / 2. + if open { 0.5 } else { 0. }), "{row}");
        assert!(near(&row[3], if open { 0. } else { 1. / 6. }), "{row}");
        assert_eq!(row[4], row[2]);
        assert_eq!(row[5], row[3]);
    }
}

#[test]
fn it_is_listed_by_what_it_is_and_what_it_measures() {
    let mut s = Session::new();
    let id = block(&mut s, json!({}));
    let e = element(&mut s, id);
    assert_eq!(e["category"], "morph");
    assert!(e.get("body").is_none(), "its body is said by `morph_body`");
    let fields = json!(["Id", "Level", "Area", "Volume", "Material", "Faces", "Edges", "Count"]);
    let made = run(&mut s, "schedule", json!({"name": "Morphs", "category": "morph", "fields": fields}));
    let key = made["id"].as_u64().unwrap();
    let Some(Element::Schedule(x)) = s.model.elements.get(key) else { panic!("{made}") };
    let rows = format!("{:?}", openarchistudio_core::schedule::table(&s.model, x).unwrap().rows);
    assert!(rows.contains("10") && rows.contains("12") && rows.contains('6'), "{rows}");
}

#[test]
fn it_is_written_to_ifc_and_saved_as_it_is() {
    use openarchistudio_core::classification::{Binding, Item, Table};
    use openarchistudio_core::model::ProjectParameter;
    use openarchistudio_core::object::IfcClass;

    let mut s = Session::new();
    let id = block(&mut s, json!({"surface": null, "shadow": {"cast": "off", "receive": false}}));
    let top = face(&mut s, id, [0., 0., 1.]);
    run(&mut s, "edit_morph", json!({"id": id, "action": "edges", "kind": "soft"}));
    run(&mut s, "edit_morph", json!({"id": id, "action": "push", "face": top, "by": 100}));
    let ifc = openarchistudio_core::ifc::export(&s.model);
    assert!(ifc.contains("'Morph'") && ifc.contains("IFCBUILDINGELEMENTPROXY"), "{}", ifc.len());
    let m = s.model_mut();
    let mut table = Table { system: "Assembly".into(), ..Table::default() };
    table.items.push(Item { code: "Deck".into(), ..Item::default() });
    table.ifc_classes.insert("Deck".into(), IfcClass { class: "IFCSLAB".into(), predefined: Some("FLOOR".into()), object_type: None });
    m.classification.tables.insert("Parts".into(), table);
    m.parameters.insert("Usage".into(), ProjectParameter { categories: vec!["morph".into()], ..ProjectParameter::default() });
    m.classification.bindings.push(Binding { table: "Parts".into(), parameter: "Usage".into(), ..Binding::default() });
    m.elements.get_mut(id).unwrap().params_mut().unwrap().insert("Usage".into(), json!("Deck"));
    let path = std::env::temp_dir().join(format!("morph-{}.arch", std::process::id()));
    run(&mut s, "save", json!({"path": path}));
    let mut back = Session::new();
    run(&mut back, "open", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    assert_eq!(morph(&back, id), morph(&s, id));
    assert!(matches!(back.model.elements.get(id), Some(Element::Morph(_))));
    let mapped = openarchistudio_core::ifc::export(&back.model);
    let old = ifc.lines().find(|line| line.contains("=IFCBUILDINGELEMENTPROXY(")).unwrap();
    let new = mapped.lines().find(|line| line.contains("=IFCSLAB(")).unwrap();
    assert_eq!(old.split('\'').nth(1), new.split('\'').nth(1));
    assert!(new.contains(".FLOOR.") && mapped.contains("'Morph Quantities'"));
    back.model_mut().elements.get_mut(id).unwrap().params_mut().unwrap().remove("Usage");
    assert!(!openarchistudio_core::ifc::export(&back.model).contains("=IFCSLAB("));
}

#[test]
fn a_profile_drawn_in_a_plan_turns_about_a_line_there() {
    let mut s = Session::new();
    // 1 m by 2 m beside a line that runs north: a cylinder on its side, on either side of the line.
    for east in [1000., -1000.] {
        let profile = json!([[5000, 0], [5000. + east, 0], [5000. + east, 2000], [5000, 2000]]);
        let made = run(&mut s, "morph", json!({"profile": profile, "axis": [[5000, -500], [5000, 3000]], "segments": 90}));
        let whole = std::f64::consts::PI * 2.;
        assert!((made["volume_m3"].as_f64().unwrap() / whole - 1.).abs() < 2e-3 && made["solid"] == true, "{made}");
        assert!((made["bottom"].as_f64().unwrap() + 1000.).abs() < 1. && (made["top"].as_f64().unwrap() - 1000.).abs() < 1., "{made}");
        let id = made["id"].as_u64().unwrap();
        let morph = s.model.morph(id).unwrap();
        let ends = morph.outlines(&s.model).concat();
        let span = |f: fn(&P2) -> f64| ends.iter().map(f).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let (x, y) = (span(|p| p.0), span(|p| p.1));
        assert!((x.0 - 4000.).abs() < 1. && (x.1 - 6000.).abs() < 1. && y.0.abs() < 1. && (y.1 - 2000.).abs() < 1., "{x:?} {y:?}");
    }
    let half =
        run(&mut s, "morph", json!({"profile": [[0, 0], [1000, 0], [1000, 2000], [0, 2000]], "axis": [[0, 0], [0, 1000]], "turn": 180}));
    assert_eq!(half["solid"], true, "{half}");
    let across = json!({"profile": [[-500, 0], [1000, 0], [1000, 2000]], "axis": [[0, 0], [0, 1000]]});
    assert!(s.execute("morph", &across).unwrap_err().contains("one side of the axis"));
}

#[test]
fn a_plan_edits_what_stands_over_a_node_or_an_edge() {
    let mut s = Session::new();
    // Turned about its corner: 1 m west and 2 m north of it.
    let id = block(&mut s, json!({"angle": 0}));
    run(&mut s, "rotate", json!({"ids": [id], "about": [1000, 1000], "angle": 90}));
    let all = run(&mut s, "edit_contour", json!({"id": id}));
    assert_eq!((all["nodes"].as_array().map(Vec::len), all["edges"].as_array().map(Vec::len)), (Some(4), Some(4)), "{all}");
    assert_eq!(all["nodes"][0]["actions"], json!(["move_node", "fillet", "chamfer", "remove_node"]));
    assert_eq!(all["edges"][0]["actions"], json!(["offset_edge", "add_node", "curve_edge"]));
    let edit = |s: &mut Session, more: Value| {
        let mut p = json!({"id": id});
        p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        let made = run(s, "edit_contour", p);
        let volume = element(s, id)["volume_m3"].as_f64().unwrap();
        run(s, "undo", json!({}));
        (made["value"].as_f64().unwrap(), volume)
    };
    let close = |(value, volume): (f64, f64), v: f64, m3: f64| (value - v).abs() < 0.011 && (volume - m3).abs() < 0.0051;
    // Its north edge, 1 m long, 500 further north.
    let north = edit(&mut s, json!({"edge": [500, 3000], "action": "offset_edge", "to": [500, 3500]}));
    assert!(close(north, 500., 2.5), "{north:?}");
    let back = edit(&mut s, json!({"edge": [500, 3000], "action": "offset_edge", "to": [500, 2900], "value": 1000}));
    assert!(close(back, 1000., 1.), "{back:?}");
    let node = edit(&mut s, json!({"node": [1000, 3000], "action": "move_node", "to": [1000, 4000]}));
    assert!(close(node, 1000., 2.5), "{node:?}");
    let cut = edit(&mut s, json!({"node": [1000, 3000], "action": "chamfer", "to": [900, 2900], "value": 200}));
    assert!(close(cut, 200., 2. - 0.02), "{cut:?}");
    let round = edit(&mut s, json!({"node": [1000, 3000], "action": "fillet", "to": [900, 2900]}));
    // The arc's middle is where the pointer is.
    assert!((round.0 - 100. * 2_f64.sqrt() / (2_f64.sqrt() - 1.)).abs() < 0.1, "{round:?}");
    let added = edit(&mut s, json!({"edge": [500, 3000], "action": "add_node", "to": [500, 4000]}));
    assert!(close(added, 1000., 2.5), "{added:?}");
    let bent = edit(&mut s, json!({"edge": [500, 3000], "action": "curve_edge", "to": [500, 3500]}));
    assert!((bent.0 - 500.).abs() < 0.01 && (bent.1 - 2. - std::f64::consts::PI / 8.).abs() < 0.01, "{bent:?}");
    let gone = edit(&mut s, json!({"node": [1000, 3000], "action": "remove_node"}));
    assert!((gone.1 - 1.).abs() < 0.01, "{gone:?}");
    assert_eq!(s.model.check(), Ok(()));
}
