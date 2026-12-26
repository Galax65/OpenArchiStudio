//! A hosted object's voids cut its host: a door's or a window's void that cuts none of its own forms (one listed before
//! them all, say) is the hole it makes in its wall, in the wall's solids (so the 3D view and sections), in plan where the cut
//! plane passes through it, and as the body of the IFC opening, in place of the rectangle of its width and height. An object
//! with no such void still cuts the rectangle.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Id;
use openarchistudio_core::render::{self, POCHE, Prim, View};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn id_of(v: Value) -> Id {
    v["id"].as_u64().unwrap()
}

/// An arched window: an opening 1000 wide and 1500 tall, whose void is a rectangle 1000 tall under a half circle of radius
/// 500, `Void Depth` (an instance length, 400 unless given) deep across the wall, listed first so it cuts none of the
/// window's own forms; then a sill board.
fn arched(s: &mut Session) {
    let mut profile = vec![json!([-500, 0]), json!([500, 0])];
    for k in 0..=16 {
        let a = std::f64::consts::PI * f64::from(k) / 16.0;
        profile.push(json!([(500.0 * a.cos()).round(), (1000.0 + 500.0 * a.sin()).round()]));
    }
    run(
        s,
        "object",
        json!({"name": "Arched", "category": "window", "types": {"A": {}},
            "parameters": [{"name": "Width", "value": 1000}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900},
                {"name": "Void Depth", "instance": true, "value": 400}],
            "forms": [
                {"void": true, "plane": "xz", "profile": profile, "from": "-Void Depth / 2", "to": "Void Depth / 2"},
                {"profile": [[-500, -40], [500, -40], [500, 40], [-500, 40]], "from": 0, "to": 40, "material": ""}
            ],
            "symbols": [{"line": [[-500, 0], [500, 0]], "subcategory": "Opening"}]}),
    );
}

/// A wall along x from 0 to 6000 of `thickness` mm, 3000 tall, and an arched window in its middle.
fn wall_with(s: &mut Session, thickness: f64, object: &str) -> (Id, Id) {
    let ty = format!("Test {thickness}");
    run(s, "type", json!({"category": "wall", "name": ty, "thickness": thickness}));
    let wall = run(s, "wall", json!({"points": [[0, 0], [6000, 0]], "type": ty, "height": 3000}))["ids"][0].as_u64().unwrap();
    let window = id_of(run(s, "window", json!({"at": [3000, 0], "object": object})));
    (wall, window)
}

/// Two walls that meet at a corner, so that the outer face of the first is longer than its middle, and a window in the
/// first whose voids are `(half width, from, to)` across the wall, 1000 tall. The wall's net area, in m².
fn corner_with(voids: &[(f64, &str, &str)]) -> f64 {
    let mut s = Session::new();
    let forms: Vec<Value> = voids
        .iter()
        .map(|&(x, from, to)| {
            json!({"void": true, "cuts": "host", "plane": "xz", "profile": [[-x, 0], [x, 0], [x, 1000], [-x, 1000]], "from": from, "to": to})
        })
        .collect();
    run(
        &mut s,
        "object",
        json!({"name": "Hole", "category": "window", "types": {"A": {}}, "forms": forms,
            "parameters": [{"name": "Width", "value": 1000}, {"name": "Height", "value": 1000}, {"name": "Sill Height", "value": 900}]}),
    );
    run(&mut s, "type", json!({"category": "wall", "name": "Thick", "thickness": 400}));
    let wall =
        run(&mut s, "wall", json!({"points": [[0, 0], [6000, 0], [6000, -4000]], "type": "Thick", "height": 3000}))["ids"][0].clone();
    run(&mut s, "window", json!({"at": [3000, 0], "object": "Hole"}));
    s.model.areas(wall.as_u64().unwrap()).unwrap().net / 1e6
}

#[test]
fn a_hole_in_two_halves_measures_as_one_right_through() {
    let whole = corner_with(&[(500., "-Wall Thickness / 2 - 2", "Wall Thickness / 2 + 2")]);
    let halves = corner_with(&[(500., "-Wall Thickness / 2 - 2", "50"), (500., "50", "Wall Thickness / 2 + 2")]);
    assert!((whole - halves).abs() < 1e-6, "{whole} {halves}");
    // One wider on one side has no single section: the area is the outer face's own.
    let narrow = corner_with(&[(500., "-Wall Thickness / 2 - 2", "50"), (700., "50", "Wall Thickness / 2 + 2")]);
    let wide = corner_with(&[(700., "-Wall Thickness / 2 - 2", "50"), (500., "50", "Wall Thickness / 2 + 2")]);
    assert!(((narrow - wide).abs() - 0.4).abs() < 1e-6, "{narrow} {wide}");
}

/// The area and the volume of a window with the forms given, as an inventory lists them.
fn measured(name: &str, forms: Value) -> [Option<f64>; 2] {
    let mut s = Session::new();
    run(
        &mut s,
        "object",
        json!({"name": name, "category": "window", "types": {"A": {}}, "forms": forms,
            "parameters": [{"name": "Width", "value": 1000}, {"name": "Height", "value": 1000}, {"name": "Sill Height", "value": 900}]}),
    );
    wall_with(&mut s, 200., name);
    let list =
        run(&mut s, "schedule", json!({"name": "All", "category": "inventory", "fields": ["Category", "Surface Area", "Net Volume"]}));
    let rows = list["rows"].as_array().unwrap();
    let row = rows.iter().find(|row| row[0] == "Window").unwrap_or_else(|| panic!("{list}"));
    [row[1].as_f64(), row[2].as_f64()]
}

#[test]
fn a_pane_without_volume_counts_by_its_faces_and_a_bare_hole_by_nothing() {
    let pane = |no_volume: bool| {
        json!([
            {"profile": [[-500, -50], [500, -50], [500, 50], [-500, 50]], "from": 0, "to": 100},
            {"plane": "xz", "no_volume": no_volume, "profile": [[-500, 100], [500, 100], [500, 1000], [-500, 1000]], "from": -10, "to": 10}
        ])
    };
    let frame = [2. * (0.1 + 0.1 + 0.01), 0.01];
    let glass = [2. * (0.9 + 0.02 + 0.018), 0.018];
    let near = |[area, volume]: [Option<f64>; 2], expected: [f64; 2]| {
        assert!((area.unwrap() - expected[0]).abs() < 0.0051 && (volume.unwrap() - expected[1]).abs() < 0.00051, "{area:?} {volume:?}");
    };
    near(measured("Full", pane(false)), [frame[0] + glass[0], frame[1] + glass[1]]);
    near(measured("Pane", pane(true)), [frame[0] + glass[0], frame[1]]);
    let hole = json!([{"void": true, "cuts": "host", "plane": "xz", "profile": [[-500, 0], [500, 0], [500, 1000], [-500, 1000]], "from": -200, "to": 200}]);
    near(measured("Hole", hole), [0., 0.]);
}

#[test]
fn a_void_deeper_than_its_wall_leaves_the_floor_beside_it() {
    let mut s = Session::new();
    arched(&mut s);
    let (_, window) = wall_with(&mut s, 200., "Arched");
    let plan = render::plan(&s.model, s.model.levels()[0].0, 1200, 900);
    let cleared: Vec<P2> = plan
        .prims
        .iter()
        .zip(&plan.owners)
        .filter(|(_, o)| **o == Some(window))
        .filter_map(|(p, _)| match p {
            Prim::Fill { rings, color, .. } if *color == render::PAPER => Some(rings.iter().flatten().map(|q| plan.view.mm(*q))),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!cleared.is_empty() && cleared.iter().all(|q| q.1.abs() < 101.), "{cleared:?}");
}

#[test]
fn a_window_shown_by_its_symbol_draws_no_cut_of_its_frame() {
    let lines = |symbols: Value, display: &str| {
        let mut s = Session::new();
        run(
            &mut s,
            "object",
            json!({"name": "Marked", "category": "window", "types": {"A": {}}, "symbols": symbols,
                "forms": [{"profile": [[-400, -20], [400, -20], [400, 20], [-400, 20]], "from": 0, "to": 2000}],
                "parameters": [{"name": "Width", "value": 900}, {"name": "Height", "value": 2100}, {"name": "Sill Height", "value": 0}]}),
        );
        let (_, window) = wall_with(&mut s, 200., "Marked");
        run(&mut s, "layers", json!({"ids": [window], "symbol": {"display": display}}));
        let plan = render::plan(&s.model, s.model.levels()[0].0, 1200, 900);
        plan.prims.iter().zip(&plan.owners).filter(|(p, o)| **o == Some(window) && matches!(p, Prim::Line { closed: true, .. })).count()
    };
    let swing = json!([{"line": [[-400, 0], [-400, 800]]}]);
    assert_eq!([lines(swing.clone(), "projected"), lines(swing, "symbolic")], [1, 0]);
    assert_eq!(lines(json!([]), "symbolic"), 1, "with no symbol its body is all there is to show");
}

/// Whether the wall is filled in the section along it `across` mm off its middle at (x, z): a point inside one of its fills.
fn wall_filled_at(s: &mut Session, wall: Id, across: f64) -> impl Fn(f64, f64) -> bool + use<> {
    let sec = id_of(run(s, "section", json!({"start": [0, across], "end": [6000, across]})));
    let view = render::section_fit(&s.model, sec, 1200, 800);
    let d = render::section(&s.model, sec, view);
    let rings: Vec<Vec<P2>> = d
        .prims
        .iter()
        .zip(&d.owners)
        .filter(|(_, o)| **o == Some(wall))
        .flat_map(|(p, _)| match p {
            Prim::Fill { rings, .. } => rings.iter().map(|r| r.iter().map(|q| view.mm(*q)).collect()).collect(),
            _ => Vec::new(),
        })
        .collect();
    run(s, "delete", json!({"ids": [sec]}));
    move |x, z| rings.iter().any(|r| openarchistudio_core::geom::contains(r, P2(x, z)))
}

#[test]
fn an_arched_windows_void_cuts_its_wall_in_its_own_shape() {
    let mut s = Session::new();
    arched(&mut s);
    let (wall, _) = wall_with(&mut s, 200.0, "Arched");
    let at = wall_filled_at(&mut s, wall, 10.0);
    assert!(at(1000.0, 1500.0) && at(3000.0, 500.0), "the wall round it");
    assert!(!at(3000.0, 1500.0) && !at(3000.0, 2300.0), "the hole, up into the arch");
    // Off the arch's middle, over its curve but under the rectangle's head: wall, where the rectangle would have cut it.
    assert!(at(2550.0, 2300.0), "the arch's haunch is wall");
    assert!(!at(2550.0, 2050.0), "under the curve, the hole");
    // The section's picture: poché at the haunch.
    let sec = id_of(run(&mut s, "section", json!({"start": [0, 10], "end": [6000, 10]})));
    let view = render::section_fit(&s.model, sec, 1200, 800);
    let pm = tiny_skia::Pixmap::decode_png(&render::section_png(&s.model, sec, view).unwrap()).unwrap();
    let px = |x: f64, z: f64| {
        let (u, v) = view.px(P2(x, z));
        let c = pm.pixel(u as u32, v as u32).unwrap();
        (c.red(), c.green(), c.blue())
    };
    assert_eq!(px(2550.0, 2300.0), (POCHE.0, POCHE.1, POCHE.2));
    assert_ne!(px(3000.0, 2300.0), (POCHE.0, POCHE.1, POCHE.2));
}

#[test]
fn the_wall_solids_round_a_void_are_its_own_shape_in_3d() {
    let mut s = Session::new();
    arched(&mut s);
    let (wall, _) = wall_with(&mut s, 200.0, "Arched");
    let solids = openarchistudio_core::view3d::solids(&s.model);
    let mine: Vec<_> = solids.iter().filter(|x| x.owner() == wall).collect();
    assert!(
        mine.iter().any(|x| matches!(x, openarchistudio_core::view3d::Solid::Mesh { cut: true, .. })),
        "cut by the void, a mesh a section cuts"
    );
    // Up through the wall's middle at the haunch: solid to the top; at the arch's crown, open from the sill to the crown.
    let spans = |x: f64| {
        // A little off the void's corners and the wall's middle, so no ray runs down an edge.
        let q = P2(x + 0.37, 13.1);
        let mut zs: Vec<(f64, f64)> = Vec::new();
        for solid in &mine {
            let tris = match solid {
                openarchistudio_core::view3d::Solid::Mesh { tris, .. } => tris.clone(),
                _ => continue,
            };
            let mut hits: Vec<f64> = tris
                .iter()
                .filter_map(|[a, b, c]| {
                    let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
                    let area = (pb - pa).cross(pc - pa);
                    if area.abs() < 1e-9 {
                        return None;
                    }
                    let (u, v) = ((q - pa).cross(pc - pa) / area, (pb - pa).cross(q - pa) / area);
                    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| a[2] + (b[2] - a[2]) * u + (c[2] - a[2]) * v)
                })
                .collect();
            hits.sort_by(f64::total_cmp);
            hits.dedup_by(|x, y| (*x - *y).abs() < 1e-3);
            zs.extend(hits.as_chunks::<2>().0.iter().map(|[a, b]| (*a, *b)));
        }
        zs
    };
    let crown = spans(3000.0);
    assert!(crown.iter().any(|(lo, hi)| (*hi - 900.0).abs() < 1.0 && *lo < 1.0), "wall under the sill: {crown:?}");
    assert!(crown.iter().any(|(lo, _)| (*lo - 2400.0).abs() < 1.0), "wall over the crown at 2400: {crown:?}");
    let haunch = spans(2550.0);
    assert!(haunch.iter().any(|(lo, _)| (*lo - 2118.0).abs() < 5.0), "wall over the curve at about 2118: {haunch:?}");
}

#[test]
fn a_void_deeper_than_the_wall_cuts_right_through_and_an_instance_depth_follows() {
    let mut s = Session::new();
    arched(&mut s);
    let (wall, window) = wall_with(&mut s, 500.0, "Arched");
    // 400 deep in a wall 500 thick: a niche 200 each way of its middle; near the faces, wall.
    let near_face = wall_filled_at(&mut s, wall, 230.0);
    assert!(near_face(3000.0, 1500.0), "400 deep leaves the wall's outer 50");
    assert!(!wall_filled_at(&mut s, wall, 0.0)(3000.0, 1500.0), "and its middle open");
    // This window's own depth past the wall's thickness: right through it.
    run(&mut s, "modify", json!({"id": window, "params": {"Void Depth": 700}}));
    assert!(!wall_filled_at(&mut s, wall, 230.0)(3000.0, 1500.0), "700 deep cuts through 500");
    assert!(!wall_filled_at(&mut s, wall, -230.0)(3000.0, 1500.0), "both faces");
    // Another window of the same object, its own depth as it was: a niche still.
    run(&mut s, "window", json!({"at": [5000, 0], "object": "Arched"}));
    let at = wall_filled_at(&mut s, wall, 230.0);
    assert!(!at(3000.0, 1500.0) && at(5000.0, 1500.0), "each window its own depth");
}

#[test]
fn a_plan_cuts_the_wall_where_the_void_is_at_its_cut_plane() {
    let mut s = Session::new();
    arched(&mut s);
    let (_, window) = wall_with(&mut s, 500.0, "Arched");
    let view = View { angle: 0.0, scale: 0.5, cx: 3000.0, cy: 0.0, width: 1200, height: 1200 };
    let pixel = |s: &Session, p: P2| {
        let pm = tiny_skia::Pixmap::decode_png(&render::png(&render::draw(&s.model, 100000, view)).unwrap()).unwrap();
        let (x, y) = view.px(p);
        let c = pm.pixel(x as u32, y as u32).unwrap();
        render::Rgb(c.red(), c.green(), c.blue())
    };
    // A niche 400 deep in 500: the wall's middle open, poché left near its faces; away from the window, all poché.
    assert_eq!(pixel(&s, P2(1000.0, 0.0)), POCHE);
    assert_ne!(pixel(&s, P2(3000.0, 0.0)), POCHE, "the void's place in the wall is open");
    assert_eq!(pixel(&s, P2(3000.0, 230.0)), POCHE, "past the niche, wall");
    run(&mut s, "modify", json!({"id": window, "params": {"Void Depth": 700}}));
    assert_ne!(pixel(&s, P2(3000.0, 230.0)), POCHE, "through, open to the face");
    // Nothing past the wall's faces is cleared: what lies there still shows.
    let d = render::draw(&s.model, 100000, view);
    let paper_past = d
        .prims
        .iter()
        .zip(&d.owners)
        .filter(|(p, o)| {
            **o == Some(window)
                && matches!(p, Prim::Fill { rings, color, .. } if *color == render::PAPER
                    && rings.iter().flatten().any(|q| view.mm(*q).1.abs() > 260.0))
        })
        .count();
    assert_eq!(paper_past, 0, "the gap stops at the wall's faces");
}

/// The STEP text of the project as IFC.
fn ifc(s: &mut Session) -> String {
    let path = std::env::temp_dir().join(format!("openarchistudio-host-void-{}-{:?}.ifc", std::process::id(), std::thread::current().id()));
    run(s, "save", json!({"path": path}));
    let text = openarchistudio_core::project_file::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    text
}

/// The entity `#n` of STEP text `text`.
fn entity<'a>(text: &'a str, n: &str) -> &'a str {
    text.lines().find(|l| l.starts_with(&format!("{n}="))).unwrap_or_else(|| panic!("no {n}"))
}

/// The body items of the opening element: the entity types its representation's items are.
fn opening_items(text: &str) -> Vec<String> {
    let opening = text.lines().find(|l| l.contains("IFCOPENINGELEMENT(") && l.contains("'Opening'")).unwrap();
    // IFCOPENINGELEMENT(guid,$,'Opening',$,$,#place,#shape,…)
    let args: Vec<&str> = opening.split(',').collect();
    let shape = args[6].trim();
    let reps = entity(text, shape);
    let rep = reps.split("(#").nth(1).unwrap().split(')').next().unwrap();
    let rep = entity(text, &format!("#{rep}"));
    // …,'Body','Tessellation',(#a,#b)); its items, the last list.
    let items = rep.rsplit('(').next().unwrap().split(')').next().unwrap();
    items
        .split(',')
        .map(|r| {
            let e = entity(text, r.trim());
            e.split('=').nth(1).unwrap().split('(').next().unwrap().to_string()
        })
        .collect()
}

#[test]
fn the_ifc_openings_body_is_the_void() {
    let mut s = Session::new();
    arched(&mut s);
    wall_with(&mut s, 200.0, "Arched");
    let text = ifc(&mut s);
    let items = opening_items(&text);
    assert_eq!(items, ["IFCTRIANGULATEDFACESET"], "the void's own shape: {items:?}");
    assert_eq!(text.matches("IFCRELVOIDSELEMENT(").count(), 1);
    assert_eq!(text.matches("IFCRELFILLSELEMENT(").count(), 1);
}

#[test]
fn an_object_with_no_void_of_its_own_still_cuts_the_rectangle() {
    for object in ["Fixed Window", "Casement Window"] {
        let mut s = Session::new();
        let (wall, _) = wall_with(&mut s, 200.0, object);
        // Its opening 1200 x 1500 at a sill of 900: open right up to its head's corners.
        let at = wall_filled_at(&mut s, wall, 10.0);
        assert!(!at(2450.0, 2350.0) && !at(3000.0, 1500.0), "{object}: the rectangle");
        assert!(at(2350.0, 1500.0) && at(3000.0, 2450.0), "{object}: wall round it");
        let solids = openarchistudio_core::view3d::solids(&s.model);
        assert!(
            solids.iter().filter(|x| x.owner() == wall).all(|x| matches!(x, openarchistudio_core::view3d::Solid::Prism { .. })),
            "{object}"
        );
        let items = opening_items(&ifc(&mut s));
        assert_eq!(items, ["IFCEXTRUDEDAREASOLID"], "{object}: {items:?}");
    }
}

#[test]
fn a_hosted_objects_void_that_cuts_none_of_its_forms_is_no_longer_said_to_cut_nothing() {
    let mut s = Session::new();
    arched(&mut s);
    let r = run(&mut s, "object", json!({"name": "Arched"}));
    let warnings = r["warnings"].to_string();
    assert!(!warnings.contains("cuts nothing"), "{warnings}");
    // A generic model's still is.
    let r = s
        .execute(
            "object",
            &json!({"name": "Lone", "category": "generic", "types": {"A": {}}, "forms": [
                {"void": true, "profile": [[0, 0], [100, 0], [100, 100], [0, 100]], "to": 100},
                {"profile": [[500, 0], [600, 0], [600, 100], [500, 100]], "to": 100}
            ]}),
        )
        .unwrap();
    assert!(r["warnings"].to_string().contains("cuts nothing"), "{r}");
}

#[test]
fn a_compound_walls_layers_follow_the_void_in_3d_and_section() {
    let mut s = Session::new();
    arched(&mut s);
    let wall =
        run(&mut s, "wall", json!({"points": [[0, 0], [6000, 0]], "type": "Exterior - 300mm", "height": 3000}))["ids"][0].as_u64().unwrap();
    let window = id_of(run(&mut s, "window", json!({"at": [3000, 0], "object": "Arched"})));
    run(&mut s, "modify", json!({"id": window, "params": {"Void Depth": 600}}));
    let layers = s.model.type_layers("wall", "Exterior - 300mm").iter().filter(|l| l.thickness > 0.0).count();
    assert!(layers > 1);
    // Each layer of the pieces the void cuts its own mesh, in its own material's colour (the wall, all one straight piece,
    // is all cut).
    let shaded = openarchistudio_core::view3d::shaded(&s.model);
    let cut: Vec<_> =
        shaded.iter().filter(|x| x.owner() == wall && matches!(x, openarchistudio_core::view3d::Solid::Mesh { .. })).collect();
    let colours: std::collections::BTreeSet<_> = cut.iter().map(|x| (x.color().0, x.color().1, x.color().2)).collect();
    let materials: std::collections::BTreeSet<_> =
        s.model.type_layers("wall", "Exterior - 300mm").iter().filter(|l| l.thickness > 0.0).map(|l| l.material.clone()).collect();
    assert!(cut.len() >= layers && colours.len() == materials.len(), "{} pieces in {colours:?}", cut.len());
    // The arch is open through every layer: the section along each face's side still finds the hole and the haunch.
    for across in [-120.0, 0.0, 120.0] {
        let at = wall_filled_at(&mut s, wall, across);
        assert!(!at(3000.0, 2300.0) && at(2550.0, 2300.0), "{across}");
    }
}

/// F10d: a window whose opening's void is listed after its frame, a box round the opening 80 deep it overlaps: `cuts`
/// as given (none: both).
fn framed(s: &mut Session, cuts: Option<&str>) {
    let mut void =
        json!({"void": true, "plane": "xz", "profile": [[-500, 0], [500, 0], [500, 1500], [-500, 1500]], "from": -300, "to": 300});
    if let Some(c) = cuts {
        void["cuts"] = json!(c);
    }
    run(
        s,
        "object",
        json!({"name": "Framed", "category": "window", "types": {"A": {}},
            "parameters": [{"name": "Width", "value": 1000}, {"name": "Height", "value": 1500}, {"name": "Sill Height", "value": 900}],
            "forms": [
                {"plane": "xz", "profile": [[-500, 0], [500, 0], [500, 50], [-500, 50]], "from": -40, "to": 40, "material": ""},
                void
            ],
            "symbols": [{"line": [[-500, 0], [500, 0]], "subcategory": "Opening"}]}),
    );
}

/// What window `id`'s object builds of it: its pieces' triangles, in all.
fn built_tris(s: &Session, id: Id) -> usize {
    let e = s.model.elements.get(id).unwrap();
    s.model.opening_pieces(e).iter().map(|p| p.tris.len()).sum()
}

#[test]
fn a_hosted_objects_void_cuts_the_wall_whatever_its_place_in_the_list() {
    // F10d: listed after the sill member it overlaps, the void still cuts the wall (before, only one listed before every
    // form it overlaps did), and still cuts the member, as a void cuts the forms listed before it.
    let mut s = Session::new();
    framed(&mut s, None);
    let f = s.model.objects["Framed"].clone();
    let values = f.values("A", &Default::default()).unwrap();
    assert_eq!(f.host_voids(&values).unwrap().len(), 1, "it cuts the wall");
    let (wall, window) = wall_with(&mut s, 200.0, "Framed");
    let at = wall_filled_at(&mut s, wall, 10.0);
    assert!(!at(3000.0, 1500.0) && at(2000.0, 1500.0), "the void's hole in the wall");
    assert_eq!(built_tris(&s, window), 0, "the member, wholly inside the void, is cut away");
    // `host`: the wall alone; the member stands.
    let mut s = Session::new();
    framed(&mut s, Some("host"));
    let (wall, window) = wall_with(&mut s, 200.0, "Framed");
    let at = wall_filled_at(&mut s, wall, 10.0);
    assert!(!at(3000.0, 1500.0) && at(2000.0, 1500.0), "host: the hole");
    assert!(built_tris(&s, window) >= 12, "host: the member stands");
    let r = run(&mut s, "object", json!({"name": "Framed"}));
    assert!(!r["warnings"].to_string().contains("cuts nothing"), "{r}");
    // `forms`: the member alone; the wall keeps the rectangle.
    let mut s = Session::new();
    framed(&mut s, Some("forms"));
    let f = s.model.objects["Framed"].clone();
    assert!(f.host_voids(&f.values("A", &Default::default()).unwrap()).unwrap().is_empty(), "forms: not the wall");
    let (_, window) = wall_with(&mut s, 200.0, "Framed");
    assert_eq!(built_tris(&s, window), 0, "forms: the member cut away");
    let items = opening_items(&ifc(&mut s));
    assert_eq!(items, ["IFCEXTRUDEDAREASOLID"], "forms: the rectangle, {items:?}");
}

#[test]
fn only_a_void_can_specify_what_it_cuts() {
    let mut s = Session::new();
    let e = s
        .execute(
            "object",
            &json!({"name": "Solid", "category": "generic", "types": {"A": {}}, "forms": [
                {"profile": [[0, 0], [100, 0], [100, 100], [0, 100]], "to": 100, "cuts": "host"}
            ]}),
        )
        .unwrap_err();
    assert!(e.contains("`cuts` says what a void cuts"), "{e}");
}

#[test]
fn an_object_round_trip_preserves_connectors_and_cuts() {
    let mut s = Session::new();
    framed(&mut s, Some("forms"));
    run(
        &mut s,
        "object",
        json!({"name": "Basin", "category": "plumbing", "types": {"A": {}},
        "forms": [{"profile": [[-250, -200], [250, -200], [250, 200], [-250, 200]], "from": 700, "to": 850}],
        "connectors": [
            {"kind": "pipe", "name": "Waste", "domain": "waste", "flow": "out", "at": [0, 150, 700], "direction": [0, 0, -1], "size": 40},
            {"kind": "pipe", "name": "Cold", "domain": "cold", "flow": "in", "at": [-100, 180, 600], "direction": [0, 1, 0], "size": 20}
        ]}),
    );
    let basin = id_of(run(&mut s, "component", json!({"object": "Basin", "at": [2000, 1000], "angle": 90})));
    let openarchistudio_core::model::Element::Component(c) = &s.model.elements[&basin] else { panic!("a component") };
    let placed = s.model.component_connectors(c);
    let connectors = s.model.objects["Basin"].connectors.clone();
    let m = openarchistudio_core::model::Model::from_json(&s.model.to_json().unwrap()).unwrap();
    assert_eq!(m.format, openarchistudio_core::model::FORMAT);
    assert_eq!(m.objects["Framed"].forms[1].cuts, Some(openarchistudio_core::object::Cuts::Forms), "the step ran");
    assert!(m.objects["Basin"].planes.iter().filter(|p| p.datum()).count() == 3, "its datums");
    assert_eq!(m.objects["Basin"].connectors, connectors);
    let openarchistudio_core::model::Element::Component(c) = &m.elements[&basin] else { panic!("a component") };
    let after = m.component_connectors(c);
    assert_eq!(after.len(), 2);
    for ((k, at, dir), (k0, at0, dir0)) in after.iter().zip(&placed) {
        assert_eq!(k, k0);
        let near = |a: &Option<[f64; 3]>, b: &Option<[f64; 3]>| match (a, b) {
            (Some(a), Some(b)) => a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9),
            _ => a == b,
        };
        assert!(near(at, at0) && near(dir, dir0), "{at:?} {dir:?} against {at0:?} {dir0:?}");
    }
    // Turned a quarter: the waste outlet 150 to the object's left is 150 west of the basin, 700 up, still facing down.
    let (_, at, dir) = &after[0];
    let at = at.unwrap();
    assert!((at[0] - 1850.0).abs() < 1e-9 && (at[1] - 1000.0).abs() < 1e-9 && (at[2] - 700.0).abs() < 1e-9, "{at:?}");
    assert!(dir.is_some_and(|d| (d[2] + 1.0).abs() < 1e-9));
}
