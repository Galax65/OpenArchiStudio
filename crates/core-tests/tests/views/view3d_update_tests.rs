use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Id;
use openarchistudio_core::testing::random::Dice;
use openarchistudio_core::testing::random::edit;
use openarchistudio_core::view3d::AZIMUTH;
use openarchistudio_core::view3d::ELEVATION;
use openarchistudio_core::view3d::MadeAgain;
use openarchistudio_core::view3d::P3;
use openarchistudio_core::view3d::Scene;
use openarchistudio_core::view3d::Tri;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

/// That `a`, a scene brought up to date, is `b`, the whole scene made again: the same triangles, faces, normals, textures'
/// ways and copies, planes numbered alike (the same triangles share one), and the same picture.
fn same(a: &Scene, b: &Scene, what: &str) {
    let differ: Vec<(Id, usize, usize)> = {
        let ids: BTreeSet<Id> = a.spans.iter().chain(&b.spans).map(|s| s.id).collect();
        fn own(x: &Scene, id: Id) -> Vec<Tri> {
            x.span(id).and_then(|s| x.tris.get(s.at.clone())).unwrap_or_default().into_owned()
        }
        ids.into_iter().filter(|id| own(a, *id) != own(b, *id)).map(|id| (id, own(a, id).len(), own(b, id).len())).collect()
    };
    if !differ.is_empty() {
        for (id, ..) in &differ {
            let (x, y) = (a.span(*id), b.span(*id));
            eprintln!("{id}: {x:?} {y:?}");
            if let (Some(x), Some(y)) = (x, y) {
                for (p, q) in a.tris.get(x.at.clone()).unwrap_or_default().iter().zip(b.tris.get(y.at.clone()).unwrap_or_default().iter()) {
                    if p != q {
                        eprintln!("  {p:?}\n  {q:?}");
                        break;
                    }
                }
            }
        }
    }
    assert!(differ.is_empty(), "{what}: the triangles of (element, brought up to date, made whole) {differ:?}");
    assert!(a.tris.iter().eq(b.tris.iter()), "{what}: triangles");
    assert_eq!(a.tris.copied(), b.tris.copied(), "{what}: the triangles held once, as copies");
    assert!(a.faces == b.faces, "{what}: faces");
    assert!(a.smooth == b.smooth, "{what}: smooth normals");
    assert_eq!(a.spans, b.spans, "{what}: spans");
    let all: HashSet<Id> = a.spans.iter().map(|s| s.id).chain([999_999]).collect();
    let boxes = a.boxes(&all);
    assert_eq!(boxes, boxed_by_triangles(a, &all), "{what}: the boxes read from the spans");
    assert_eq!(boxes, b.boxes(&all), "{what}: boxes");
    assert!(!boxes.contains_key(&999_999), "{what}: a box of nothing the scene draws");
    assert_eq!((&a.masses, &a.levels), (&b.masses, &b.levels), "{what}: masses and levels");
    let (mut there, mut back) = (HashMap::new(), HashMap::new());
    for (k, (p, q)) in a.planes.iter().zip(&b.planes).enumerate() {
        assert_eq!(*there.entry(*p).or_insert(*q), *q, "{what}: triangle {k}'s plane is another's");
        assert_eq!(*back.entry(*q).or_insert(*p), *p, "{what}: triangle {k}'s plane is another's");
    }
    assert_eq!(a.placements.len(), b.placements.len(), "{what}: copies");
    for ((i, c), (j, d)) in a.placements.iter().zip(&b.placements) {
        assert_eq!((i, c.owner, c.at, c.axes), (j, d.owner, d.at, d.axes), "{what}: a copy");
        assert_eq!(a.shapes.get(c.shape), b.shapes.get(d.shape), "{what}: a copy's shape");
    }
    for t in b.tris.iter() {
        let k = t.texture() as usize;
        assert_eq!(a.skins.get(k).is_some_and(Option::is_some), b.skins.get(k).is_some_and(Option::is_some), "{what}: texture {k}");
    }
    let cam = b.fit(AZIMUTH, ELEVATION, 240, 180);
    assert!(a.render(&cam, &[]).png() == b.render(&cam, &[]).png(), "{what}: the picture");
}

/// The box round each of `ids`' triangles, found from the triangles themselves (after BIMCraft's test, MIT, commit 53731480ee5f):
/// what [`Scene::boxes`] reads from the elements' spans, for a tool's preview to ask on every frame.
fn boxed_by_triangles(scene: &Scene, ids: &HashSet<Id>) -> BTreeMap<Id, (P3, P3)> {
    let mut out: BTreeMap<Id, (P3, P3)> = BTreeMap::new();
    for t in scene.tris.iter().filter(|t| ids.contains(&t.owner)) {
        let (lo, hi) = out.entry(t.owner).or_insert(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
        for p in &t.p {
            for i in 0..3 {
                (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]));
            }
        }
    }
    out
}

/// Runs `cmd` and holds the scene brought up to date to the whole one: the scene after.
fn held(s: &mut Session, scene: Scene, cmd: &str, p: &Value) -> Scene {
    let before = Arc::clone(&s.model);
    if s.execute(cmd, p).is_err() {
        return scene;
    }
    let up = scene.update(&before, &s.model);
    same(&up, &Scene::new(&s.model), &format!("{cmd} {p}"));
    up
}

fn of(s: &Session, category: &str) -> Vec<Id> {
    s.model.elements.iter().filter(|(_, e)| e.category() == category).map(|(id, _)| *id).collect()
}

#[test]
fn a_scene_brought_up_to_date_by_an_edit_is_the_scene_made_whole() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}
               floor {}
               component {"object": "Table", "variant": "1600 x 900", "at": [2000, 3000], "angle": 30}
               component {"object": "Table", "variant": "1600 x 900", "at": [5000, 3000]}"#,
    )
    .unwrap();
    let mut scene = Scene::new(&s.model);
    let walls = of(&s, "wall");
    let level = of(&s, "level")[0];
    let table = of(&s, "component")[0];
    let edits = [
        ("move", json!({"ids": [walls[1]], "by": [500, 0]})),
        ("move", json!({"ids": [walls[0]], "by": [0, 300], "end": "end"})),
        ("modify", json!({"id": walls[2], "height": 4000})),
        ("modify", json!({"id": level, "elevation": 500})),
        ("paint", json!({"ids": [walls[0]], "face": "exterior", "material": "Timber"})),
        ("shaft", json!({"boundary": [[3000, 3000], [4000, 3000], [4000, 4000], [3000, 4000]]})),
        ("move", json!({"ids": [table], "by": [1000, 500]})),
        ("copy", json!({"ids": [table], "by": [0, 1500]})),
        ("component", json!({"object": "Chair", "at": [6000, 1000]})),
        ("delete", json!({"ids": [of(&s, "door")[0]]})),
        ("wall", json!({"points": [[4000, 0], [4000, 6000]]})),
        ("material", json!({"name": "Timber", "color": [200, 40, 40]})),
        ("delete", json!({"ids": [walls[3]]})),
    ];
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
    // An undo and a redo: one model of the history for another.
    for step in ["undo", "redo", "undo"] {
        let before = Arc::clone(&s.model);
        s.execute(step, &json!({})).unwrap();
        let up = scene.update(&before, &s.model);
        same(&up, &Scene::new(&s.model), step);
        scene = up;
    }
}

/// A window rising past its wall's top (issue #215) notches the wall: each edit of the window, of the wall's height or of
/// what its top follows brings the notch up to date, as the scene made whole has it.
#[test]
fn a_window_past_its_walls_top_keeps_its_notch_up_to_date_through_edits() {
    let mut s = Session::new();
    s.script(
        r#"type {"category": "window", "name": "Tall", "width": 1200, "height": 1100, "sill": 30}
               wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true, "height": 1060}
               window {"wall": 100002, "offset": 4000, "type": "Tall"}
               roof {"boundary": [[-600, -600], [8600, -600], [8600, 6600], [-600, 6600]], "gable": true}"#,
    )
    .unwrap();
    let mut scene = Scene::new(&s.model);
    let (walls, window, roof) = (of(&s, "wall"), of(&s, "window")[0], of(&s, "roof")[0]);
    let edits = [
        ("modify", json!({"id": walls[0], "height": 900})),
        ("modify", json!({"id": window, "sill": 500})),
        ("modify", json!({"id": walls[0], "height": 2000})),
        ("modify", json!({"id": walls[0], "height": 1060})),
        ("move", json!({"ids": [window], "by": [1500, 0]})),
        ("modify", json!({"ids": walls, "attach_top": roof})),
        ("modify", json!({"ids": walls, "attach_top": null})),
        ("copy", json!({"ids": [walls[0]], "by": [0, -3000]})),
        ("delete", json!({"ids": [window]})),
    ];
    let steps = s.history().len();
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
    assert_eq!(s.history().len(), steps + edits.len(), "every edit is made: {:?}", &s.history()[steps..]);
    assert!(s.model.elements.values().filter(|e| matches!(e, openarchistudio_core::model::Element::Window(_))).count() == 1, "the copy's");
}

/// Framed walls' members are their walls' triangles: an edit of a window in one, of a wall it meets, of the roof its top
/// is attached to or of the framing type (the library alone) brings them up to date, as the scene made whole has them.
#[test]
fn a_framed_walls_members_follow_its_window_its_neighbours_its_roof_and_its_framing_type() {
    let mut s = Session::new();
    s.script(
            r#"type {"category": "wall", "name": "2x4", "layers": [{"function": "finish", "material": "Plaster", "thickness": 13}, {"function": "structure", "material": "Timber", "thickness": 89}]}
               wall {"points": [[0,0],[6000,0],[6000,4000],[0,4000]], "closed": true, "type": "2x4", "height": 2448}
               window {"wall": 100002, "offset": 2000}
               door {"wall": 100003, "offset": 2000}
               roof {"boundary": [[-600, -600], [6600, -600], [6600, 4600], [-600, 4600]], "level": "Level 1", "offset": 2448, "slope": 20}"#,
        )
        .unwrap();
    let walls = of(&s, "wall");
    s.execute("frame", &json!({"ids": walls})).unwrap();
    let mut scene = Scene::new(&s.model);
    let (window, roof) = (of(&s, "window")[0], of(&s, "roof")[0]);
    let edits = [
        ("move", json!({"ids": [window], "by": [700, 0]})),
        ("modify", json!({"id": window, "sill": 400})),
        ("type", json!({"category": "framing", "name": "2x4 @ 406", "spacing": 609.6})),
        ("move", json!({"ids": [walls[1]], "by": [400, 0]})),
        ("modify", json!({"ids": walls, "attach_top": roof})),
        ("modify", json!({"id": roof, "slope": 30})),
        ("wall", json!({"points": [[3000, 0], [3000, 4000]], "type": "2x4", "height": 2448})),
        ("unframe", json!({"id": walls[2]})),
        ("graphics", json!({"view": "{3D}", "hide": ["framing"]})),
        ("delete", json!({"ids": [window]})),
    ];
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
}

/// A framed floor's members are its triangles: a beam moved under it or away, a wall raised to bear it, a partition put on
/// it, an opening cut, the framing type or the floor type edited (the library alone) bring them up to date, as the scene
/// made whole has them.
#[test]
fn a_framed_floors_members_follow_the_beams_and_walls_under_it_the_walls_on_it_its_openings_and_its_types() {
    let mut s = Session::new();
    s.script(
            r#"type {"category": "floor", "name": "2x8", "layers": [{"function": "substrate", "material": "Timber", "thickness": 18}, {"function": "structure", "material": "Timber", "thickness": 184}]}
               type {"category": "wall", "name": "2x4", "layers": [{"function": "structure", "material": "Timber", "thickness": 89}]}
               type {"category": "beam", "name": "3-2x10", "width": 114, "depth": 235}
               beam {"points": [[0, 3000], [7000, 3000]], "type": "3-2x10", "offset": -202}
               beam {"points": [[0, 9000], [7000, 9000]], "type": "3-2x10", "offset": -202}
               wall {"points": [[0, -2000], [7000, -2000]], "type": "2x4", "base_offset": -2000, "height": 1500}
               floor {"boundary": [[0, 0], [7000, 0], [7000, 6000], [0, 6000]], "type": "2x8"}"#,
        )
        .unwrap();
    let floor = of(&s, "floor")[0];
    s.execute("frame", &json!({"id": floor, "angle": 90})).unwrap();
    let mut scene = Scene::new(&s.model);
    let (beams, wall) = (of(&s, "beam"), of(&s, "wall")[0]);
    let edits = [
        ("move", json!({"ids": [beams[0]], "by": [0, 900]})),
        ("move", json!({"ids": [beams[1]], "by": [0, -6000]})),
        ("modify", json!({"id": beams[0], "offset": -400})),
        ("move", json!({"ids": [wall], "by": [0, 3500]})),
        ("modify", json!({"id": wall, "height": 1798})),
        ("wall", json!({"points": [[3500, 200], [3500, 5800]], "type": "2x4", "height": 2448})),
        ("modify", json!({"id": floor, "openings": [[[1000, 1000], [2000, 1000], [2000, 2200], [1000, 2200]]]})),
        ("type", json!({"category": "framing", "name": "2x4 @ 406", "spacing": 609.6, "bridging": 1500})),
        ("type", json!({"category": "framing", "name": "2x4 @ 406", "lap": 300})),
        ("frame", json!({"id": floor, "angle": 0})),
        (
            "type",
            json!({"category": "floor", "name": "2x8", "layers": [{"function": "structure", "material": "Timber", "thickness": 235}]}),
        ),
        ("graphics", json!({"view": "{3D}", "hide": ["floorframing"]})),
        ("graphics", json!({"view": "{3D}", "show": ["floorframing"]})),
        ("delete", json!({"ids": [beams[0]]})),
        ("unframe", json!({"id": floor})),
    ];
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
}

/// A framed roof's members are its triangles: a wall or a beam under it moved, its slope changed, an opening cut, the
/// framing type or the roof type edited (the library alone) bring them up to date, as the scene made whole has them.
#[test]
fn a_framed_roofs_members_follow_the_walls_and_beams_under_it_its_slope_its_openings_and_its_types() {
    let mut s = Session::new();
    s.script(
            r#"type {"category": "roof", "name": "2x10", "layers": [{"function": "substrate", "material": "Timber", "thickness": 11}, {"function": "structure", "material": "Timber", "thickness": 235}]}
               type {"category": "wall", "name": "2x4", "layers": [{"function": "structure", "material": "Timber", "thickness": 89}]}
               type {"category": "beam", "name": "LVL", "width": 89, "depth": 302}
               beam {"points": [[0, 1500], [8000, 1500]], "type": "LVL", "offset": 3266.03}
               wall {"points": [[0, 500], [8000, 500]], "type": "2x4", "height": 1000}
               roof {"boundary": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "gables": [1, 3], "slope": 30, "type": "2x10", "level": "Level 1", "offset": 2400, "overhang": 0}"#,
        )
        .unwrap();
    let roof = of(&s, "roof")[0];
    let (beam, wall) = (of(&s, "beam")[0], of(&s, "wall")[0]);
    s.execute("modify", &json!({"id": wall, "attach_top": roof})).unwrap();
    s.execute("frame", &json!({"ids": [roof, wall]})).unwrap();
    let mut scene = Scene::new(&s.model);
    let edits = [
        ("move", json!({"ids": [beam], "by": [0, 900]})),
        ("modify", json!({"id": beam, "offset": 2000})),
        ("move", json!({"ids": [wall], "by": [0, 300]})),
        ("modify", json!({"id": roof, "slope": 35})),
        ("modify", json!({"id": roof, "openings": [[[1000, 1000], [2000, 1000], [2000, 2200], [1000, 2200]]]})),
        ("type", json!({"category": "framing", "name": "2x4 @ 406", "spacing": 609.6, "bridging": 1500, "rim": true})),
        ("type", json!({"category": "framing", "name": "2x4 @ 406", "lap": 300, "stock": [2440, 3050], "ridge": false})),
        (
            "type",
            json!({"category": "roof", "name": "2x10", "layers": [{"function": "structure", "material": "Timber", "thickness": 184}]}),
        ),
        ("graphics", json!({"view": "{3D}", "hide": ["roofframing"]})),
        ("graphics", json!({"view": "{3D}", "show": ["roofframing"]})),
        ("delete", json!({"ids": [beam]})),
        ("unframe", json!({"id": roof})),
    ];
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
}

#[test]
fn a_level_moved_brings_anchored_curtain_rows_up_to_date_as_made_whole() {
    let mut s = Session::new();
    s.script(
            r#"level {"elevation": 3500}
               type {"category": "wall", "name": "Facade", "curtain": {"columns": {"segments": [1500]}, "rows": {"segments": [1000]}, "anchor_rows": true}}
               wall {"points": [[0,0],[9000,0]], "type": "Facade", "height": 8000}"#,
        )
        .unwrap();
    let mut scene = Scene::new(&s.model);
    let level = s.model.levels()[1].0;
    scene = held(&mut s, scene, "modify", &json!({"id": level, "elevation": 4200}));
    held(&mut s, scene, "level", &json!({"elevation": 6500}));
}

#[test]
fn a_curtain_wall_s_copies_are_brought_up_to_date_as_made_whole() {
    let mut s = Session::new();
    s.script(
        r#"type {"category": "wall", "name": "Facade", "curtain": {"columns": {"segments": [1500]}, "rows": {"segments": [1000]}}}
               wall {"points": [[0,0],[9000,0]], "type": "Facade"}
               wall {"points": [[0,5000],[6000,9000]], "type": "Facade"}
               component {"object": "Table", "variant": "1600 x 900", "at": [2000, 3000]}"#,
    )
    .unwrap();
    let mut scene = Scene::new(&s.model);
    assert!(scene.placements.len() > 50, "{} copies", scene.placements.len());
    let walls = of(&s, "wall");
    let edits = [
        ("move", json!({"ids": [walls[0]], "by": [500, 700]})),
        ("modify", json!({"id": walls[1], "height": 4000})),
        ("move", json!({"ids": [of(&s, "component")[0]], "by": [100, 0]})),
        ("copy", json!({"ids": [walls[1]], "by": [0, 6000]})),
        ("wall", json!({"points": [[0,-3000],[4500,-3000]], "type": "Facade"})),
        ("delete", json!({"ids": [walls[0]]})),
    ];
    for (cmd, p) in &edits {
        scene = held(&mut s, scene, cmd, p);
    }
    for step in ["undo", "redo", "undo"] {
        let before = Arc::clone(&s.model);
        s.execute(step, &json!({})).unwrap();
        let up = scene.update(&before, &s.model);
        same(&up, &Scene::new(&s.model), step);
        scene = up;
    }
}

#[test]
fn random_edits_of_a_tower_bring_its_scene_up_to_date_as_made_whole() {
    let model = openarchistudio_core::sample::tower::small_tower(1).unwrap();
    openarchistudio_test_support::at_once([1u64, 2], |seed| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        openarchistudio_core::testing::random::frame_some(&mut s);
        let mut scene = Scene::new(&s.model);
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ seed);
        for _ in 0..25 {
            let (cmd, p) = edit(&mut s, &mut dice);
            scene = held(&mut s, scene, &cmd, &p);
        }
    });
}

/// The other kinds and commands (3D dimensions, camera views, shaped floors, roofs with a slope for each edge, a wall's top
/// offset, bars, plan symbols…) edited at random: the scene brought up to date by each is the one made whole.
#[test]
fn random_edits_of_the_other_kinds_bring_the_scene_up_to_date_as_made_whole() {
    let model = openarchistudio_core::sample::tower::small_tower(1).unwrap();
    openarchistudio_test_support::at_once([1u64, 2], |seed| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        let mut scene = Scene::new(&s.model);
        let mut dice = Dice(0x3d3d_7a11_c0de_0188 ^ seed);
        for _ in 0..30 {
            let (cmd, p) = openarchistudio_core::testing::random::edit_more(&mut s, &mut dice);
            scene = held(&mut s, scene, &cmd, &p);
        }
    });
}

#[test]
fn inserts_follow_their_wall_but_not_its_top_or_neighbouring_solids() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[14000,0]], "height": 3000}
           door {"wall": 100002, "offset": 1500}
           window {"wall": 100002, "offset": 4500}
           window {"wall": 100002, "offset": 8000}
           window {"wall": 100002, "offset": 11500}
           floor {"boundary": [[0,-1200],[14000,-1200],[14000,1200],[0,1200]], "offset": 1600}
           beam {"points": [[0,0],[14000,0]], "offset": 1800}
           column {"at": [1500,0]}
           wall {"points": [[14000,0],[14000,4000]], "height": 3000}"#,
    )
    .unwrap();
    let wall = of(&s, "wall")[0];
    let neighbour = of(&s, "wall")[1];
    let floor = of(&s, "floor")[0];
    let beam = of(&s, "beam")[0];
    let column = of(&s, "column")[0];
    let mut inserts = of(&s, "door");
    inserts.extend(of(&s, "window"));
    assert_eq!(inserts.len(), 4);
    // Keep even the move of the wall and all its inserts below the whole-scene threshold.
    for i in 0..32 {
        s.execute("column", &json!({"at": [i * 1000, 18000]})).unwrap();
    }
    let mut scene = Scene::new(&s.model);
    for (cmd, edit, id, follow) in [
        ("modify", json!({"id": wall, "height": 3800}), wall, false),
        ("modify", json!({"id": floor, "boundary": [[0,-1200],[14000,-1200],[10000,1200],[0,1200]]}), floor, false),
        ("modify", json!({"id": beam, "offset": 1400}), beam, false),
        ("move", json!({"ids": [column], "by": [3000,0]}), column, false),
        ("move", json!({"ids": [wall], "by": [0,-400]}), wall, true),
        ("modify", json!({"id": wall, "base_offset": 300}), wall, true),
    ] {
        let before = Arc::clone(&s.model);
        s.execute(cmd, &edit).unwrap();
        let MadeAgain::Some(made) = scene.made_again(&before, &s.model, &|| false) else { panic!("whole scene for {edit}") };
        assert!(made.contains_key(&id), "{edit}");
        if id == wall && !follow {
            assert!(made.contains_key(&neighbour), "{edit}");
        }
        for insert in &inserts {
            assert_eq!(made.contains_key(insert), follow, "{insert} for {edit}");
        }
        scene = scene.update(&before, &s.model);
        same(&scene, &Scene::new(&s.model), cmd);
    }
}

#[test]
fn moving_a_freestanding_chair_rebuilds_only_that_chair() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
           floor {}
           component {"object": "Chair", "at": [1300, 400]}
           component {"object": "Chair", "at": [1900, 400]}"#,
    )
    .unwrap();
    let before = Arc::clone(&s.model);
    let scene = Scene::new(&before);
    let chair = of(&s, "component")[0];
    s.execute("move", &json!({"ids":[chair],"by":[100,0]})).unwrap();
    let MadeAgain::Some(made) = scene.made_again(&before, &s.model, &|| false) else { panic!("whole scene") };
    assert_eq!(made.keys().copied().collect::<Vec<_>>(), [chair]);
    same(&scene.update(&before, &s.model), &Scene::new(&s.model), "chair moved");
}

#[test]
fn an_edit_makes_again_what_it_touched_not_the_model() {
    let model = openarchistudio_core::sample::tower::small_tower(2).unwrap();
    let mut s = Session::new();
    s.reset(model, None);
    let scene = Scene::new(&s.model);
    let before = Arc::clone(&s.model);
    let wall = of(&s, "wall").into_iter().find(|w| s.execute("move", &json!({"ids": [w], "by": [0, 200]})).is_ok()).unwrap();
    let MadeAgain::Some(made) = scene.made_again(&before, &s.model, &|| false) else { panic!("the whole scene made again") };
    let all = s.model.elements.len();
    assert!(made.contains_key(&wall));
    assert!(made.len() * 20 < all, "{} of {all} made again", made.len());
}

/// What an edit costs the 10-storey annotated tower's scene, against making it whole: `cargo test --release -p openarchistudio-core-tests
/// update_speed -- --ignored --nocapture`.
#[test]
#[ignore]
fn update_speed() {
    use std::time::Instant;
    let model = openarchistudio_core::sample::tower::annotated(openarchistudio_core::sample::tower::Plate::REFERENCE, 10).unwrap();
    let mut s = Session::new();
    s.reset(model, None);
    s.model.lookup();
    let t = Instant::now();
    let mut scene = Scene::new(&s.model);
    eprintln!("whole scene: {:.2} s, {} triangles", t.elapsed().as_secs_f64(), scene.tris.len());
    let of = |s: &Session, c: &str| s.model.elements.iter().find(|(_, e)| e.category() == c).map(|(id, _)| *id);
    let level = s.model.levels().into_iter().nth(5).map(|(id, _)| id);
    let edits = [
        ("move a wall", "move", json!({"ids": [of(&s, "wall")], "by": [0, 100]})),
        ("move a component", "move", json!({"ids": [of(&s, "component")], "by": [300, 0]})),
        ("a level's elevation", "modify", json!({"id": level, "elevation": 20_100})),
    ];
    for (what, cmd, p) in edits {
        let before = Arc::clone(&s.model);
        if let Err(e) = s.execute(cmd, &p) {
            eprintln!("{what}: {e}");
            continue;
        }
        s.model.lookup();
        let t = Instant::now();
        let made = match scene.made_again(&before, &s.model, &|| false) {
            MadeAgain::Some(m) => m.len(),
            _ => usize::MAX,
        };
        let found = t.elapsed().as_secs_f64();
        let up = scene.update(&before, &s.model);
        let updated = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let mesh = openarchistudio_core::view3d::gpu::Mesh::new(&up, &openarchistudio_core::graphics::Look::of_3d(&s.model));
        let meshed = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let whole = Scene::new(&s.model);
        eprintln!(
            "{what}: {made} elements made again in {found:.3} s; brought up to date {:.3} s; whole {:.2} s; mesh {meshed:.2} s ({})",
            updated - found,
            t.elapsed().as_secs_f64(),
            mesh.is_ok()
        );
        drop(whole);
        scene = up;
    }
}
