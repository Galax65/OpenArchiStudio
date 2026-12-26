use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::model::TOL;
use openarchistudio_core::walls;
use openarchistudio_core::walls::index::*;
use serde_json::json;

#[test]
fn indexed_joins_match_brute_force_for_storeys_arcs_tall_and_attached_walls() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    s.execute("wall", &json!({"points":[[14000,0],[18000,0]],"arc":90,"height":9000})).unwrap();
    s.execute("wall", &json!({"points":[[0,0],[0,-5000]],"base_offset":-10000,"height":1000000})).unwrap();
    for level in ["Level 1", "Level 2"] {
        s.execute("wall", &json!({"points":[[0,0],[6000,0],[6000,4000]],"level":level})).unwrap();
    }
    agree(&s.model);
    // Walls meeting on the tiles' edges (every 6 m), crossing, and ending on each other, storeys apart.
    agree(&openarchistudio_core::sample::tower::small_tower(2).unwrap());
}

#[test]
fn the_runs_near_a_point_or_a_box_from_the_lookup_are_the_indexs() {
    let mut s = Session::new();
    s.reset(openarchistudio_core::sample::tower::small_tower(2).unwrap_or_else(|e| panic!("{e}")), None);
    // Footings under walls, a sloped beam, a steep pipe the lookup doesn't band, and runs on the tiles' edges.
    for (cmd, p) in [
        ("strip_footing", json!({"points": [[0, 0], [12000, 0]]})),
        ("beam", json!({"points": [[6000, 6000], [18000, 6000]], "offset": 3000, "end_offset": 3600})),
        ("pipe", json!({"points": [[12000, 12000], [12010, 12000]], "offset": 0, "end_offset": 3000})),
        ("conduit", json!({"points": [[5999, 0], [6001, 12000]], "offset": 2500})),
    ] {
        s.execute(cmd, &p).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    }
    let m = &s.model;
    let (index, near) = (Index::new(m), RunsNear::new(m));
    let mut asked = 0;
    for e in m.elements.values() {
        let boxed = match e {
            Element::Wall(w) => Some((openarchistudio_core::derived::axis_box(w), m.base_z(w) - TOL, m.top_z(w) + TOL)),
            e => m.run_geom(e).map(|g| {
                let (lo, hi) = g.z_span();
                ([g.a[0].min(g.b[0]), g.a[1].min(g.b[1]), g.a[0].max(g.b[0]), g.a[1].max(g.b[1])], lo, hi)
            }),
        };
        let Some((b, lo, hi)) = boxed else { continue };
        assert_eq!(near.runs_near_box(b, 2.0 * TOL, lo, hi), index.runs_near_box(b, 2.0 * TOL, lo, hi), "{e:?}");
        for p in [P2(b[0], b[1]), P2(b[2], b[3])] {
            assert_eq!(near.runs_near(p, lo - TOL, hi + TOL), index.runs_near(p, lo - TOL, hi + TOL), "{e:?} at {p:?}");
        }
        asked += 1;
    }
    assert!(asked > 100, "{asked}");
    for (lo, hi) in [(f64::NEG_INFINITY, f64::INFINITY), (f64::NAN, 1.0), (0.0, 1e13)] {
        assert_eq!(near.runs_near(P2(6000.0, 0.0), lo, hi), index.runs_near(P2(6000.0, 0.0), lo, hi));
        assert_eq!(near.runs_near(P2(f64::NAN, 0.0), lo, hi), index.runs_near(P2(f64::NAN, 0.0), lo, hi));
        assert_eq!(near.runs_near_box([0.0, 0.0, 1e13, 1.0], 0.0, lo, hi), index.runs_near_box([0.0, 0.0, 1e13, 1.0], 0.0, lo, hi));
    }
}

#[test]
fn an_index_brought_up_to_date_by_random_edits_is_the_one_made_of_every_element() {
    // Each command's model asks its index, brought up to date from the one before (`Model::wall_index` holds it to the
    // index made of every element in tests): walls moved, copied and deleted with their doors, runs, a level's
    // walls attached to a roof, undo and redo.
    let model = openarchistudio_core::sample::tower::small_tower(1).unwrap_or_else(|e| panic!("{e}"));
    let mut s = Session::new();
    s.reset(model, None);
    openarchistudio_core::testing::random::frame_some(&mut s);
    let level = s.model.levels()[0].0;
    let roof = s
            .execute("roof", &json!({"boundary": [[-1000, -1000], [13000, -1000], [13000, 7000], [-1000, 7000]], "slope": 20, "level": level, "offset": 3500}))
            .unwrap_or_else(|e| panic!("{e}"))["id"]
            .clone();
    let under = |w: &openarchistudio_core::model::Wall| {
        [w.start, w.end].iter().all(|q| (0.0..=12000.0).contains(&q.0) && (0.0..=6000.0).contains(&q.1))
    };
    let walls: Vec<Id> = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(w) if under(w))).map(|(id, _)| *id).collect();
    let attached = walls.iter().filter(|w| s.execute("modify", &json!({"id": w, "attach_top": roof})).is_ok()).count();
    assert!(attached > 0, "no wall under the roof attached to it: {walls:?}");
    s.model.wall_index();
    let mut dice = openarchistudio_core::testing::random::Dice(0x1d3c_5e7f_9a0b_2c4d);
    let mut updated = 0;
    for n in 0..60 {
        let (cmd, p) = if n % 7 == 6 {
            (if n % 2 == 0 { "undo" } else { "redo" }.to_string(), json!({}))
        } else {
            openarchistudio_core::testing::random::edit(&mut s, &mut dice)
        };
        if s.execute(&cmd, &p).is_ok() {
            updated += 1;
        }
        s.model.wall_index();
    }
    assert!(updated > 20, "{updated}");
    // The roof raised and pitched: the walls attached to it change their heights, though not themselves.
    for p in [json!({"id": roof, "offset": 4200}), json!({"id": roof, "slope": 35})] {
        s.execute("modify", &p).unwrap_or_else(|e| panic!("{p}: {e}"));
        s.model.wall_index();
    }
}

/// Each wall's geometry found through the index is what it is found among every wall.
fn agree(m: &Model) {
    let index = Index::new(m);
    for (&id, e) in &m.elements {
        if !matches!(e, Element::Wall(_)) {
            continue;
        }
        assert_eq!(walls::centre_line(m, id), walls::centre_line_in(m, id, Some(&index)), "wall {id}");
        for end in [false, true] {
            assert_eq!(walls::cap(m, id, end), walls::cap_in(m, id, end, Some(&index)));
        }
        assert_eq!(walls::outline(m, id), walls::outline_in(m, id, Some(&index)));
        assert_eq!(walls::layer_lines(m, id), walls::layer_lines_in(m, id, Some(&index)));
        for openings in [false, true] {
            let a = walls::prisms(m, id, openings);
            let b = walls::prisms_in(m, id, openings, Some(&index));
            assert_eq!(a, b);
        }
    }
}
