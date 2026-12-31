//! Wall layers in a section and in the 3D view where walls meet, by their building materials' priorities.

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::graphics::{Detail, Look};
use openarchistudio_core::ids::Id;
use openarchistudio_core::render::*;
use openarchistudio_core::view3d::{self, CapSource, Solid};
use openarchistudio_core::walls::{self, run_on::skins};
use serde_json::json;

const COLOURS: [(&str, u16, [u8; 3]); 4] = [
    ("Plaster", 100, [200, 10, 10]),
    ("Block", 700, [10, 200, 10]),
    ("Wool", 200, [10, 10, 200]),
    ("Partition block", 600, [200, 200, 10]),
];

/// Plaster 15, block 200, wool 80, plaster 15; and a partition of plaster 15, block 80, plaster 15.
fn project() -> Session {
    let mut s = Session::new();
    for (name, priority, color) in COLOURS {
        s.execute("material", &json!({"name": name, "color": color, "building": {"priority": priority}})).unwrap();
    }
    let layer = |f: &str, m: &str, t: f64| json!({"function": f, "material": m, "thickness": t});
    let outer = [
        layer("finish", "Plaster", 15.0),
        layer("structure", "Block", 200.0),
        layer("thermal", "Wool", 80.0),
        layer("finish", "Plaster", 15.0),
    ];
    let inner = [layer("finish", "Plaster", 15.0), layer("structure", "Partition block", 80.0), layer("finish", "Plaster", 15.0)];
    for (name, layers) in [("Outer", &outer[..]), ("Inner", &inner[..])] {
        s.execute("type", &json!({"category": "wall", "name": name, "layers": layers})).unwrap();
    }
    s
}

fn wall(s: &mut Session, kind: &str, a: [f64; 2], b: [f64; 2], height: f64) -> Id {
    let made = s.execute("wall", &json!({"points": [a, b], "type": kind, "location": "center", "height": height})).unwrap();
    made["ids"][0].as_u64().unwrap() as Id
}

/// A host along x, its wool to the south, and a partition that comes to it from there, `height` high.
fn tee(height: f64) -> (Session, Id, Id) {
    let mut s = project();
    let host = wall(&mut s, "Outer", [0.0, 0.0], [6000.0, 0.0], 3000.0);
    let stem = wall(&mut s, "Inner", [3000.0, -3000.0], [3000.0, 0.0], height);
    (s, host, stem)
}

fn triangles(s: &Solid) -> Vec<[[f64; 3]; 3]> {
    let mut out = Vec::new();
    s.tris(&mut out);
    out.into_iter().map(|t| t.p).collect()
}

/// Whether a closed surface is round a point: an odd number of its triangles lie over it.
fn holds(tris: &[[[f64; 3]; 3]], q: P2, z: f64) -> bool {
    let over = tris.iter().filter(|[a, b, c]| {
        let (pa, pb, pc) = (P2(a[0], a[1]), P2(b[0], b[1]), P2(c[0], c[1]));
        let area = (pb - pa).cross(pc - pa);
        let (u, v) = ((q - pa).cross(pc - pa) / area, (pb - pa).cross(q - pa) / area);
        area.abs() > 1e-6 && u >= 0.0 && v >= 0.0 && u + v <= 1.0 && a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]) > z
    });
    over.count() % 2 == 1
}

type Made = Vec<(Id, &'static str, Vec<[[f64; 3]; 3]>)>;

/// The walls' layers as the 3D view has them, with the material of each.
fn made(s: &Session) -> Made {
    let of = |x: &Solid| {
        let (Solid::Prism { color, .. } | Solid::Mesh { color, .. }) = x else { return None };
        COLOURS.iter().find(|(.., c)| *c == [color.0, color.1, color.2]).map(|(name, ..)| *name)
    };
    let solids = view3d::shaded(&s.model).into_iter().filter(|x| s.model.wall(x.owner()).is_some());
    solids.map(|x| (x.owner(), of(&x).expect("a wall's solid is in one of its layers"), triangles(&x))).collect()
}

fn at(made: &Made, q: P2, z: f64) -> Vec<(Id, &'static str)> {
    made.iter().filter(|(.., t)| holds(t, q, z)).map(|(id, name, _)| (*id, *name)).collect()
}

/// At every point round `middle` the layers in 3D are those of a plan cut at that height, never two and never none in a wall.
fn as_in_plan(s: &Session, ids: &[Id], middle: P2, heights: &[f64], what: &str) {
    let made = made(s);
    for &z in heights {
        let stands = |id: &Id| s.model.wall(*id).is_some_and(|w| s.model.base_z(w) <= z && z < s.model.top_z(w));
        let meeting: Vec<Id> = ids.iter().copied().filter(stands).collect();
        let plan: Vec<_> = meeting.iter().map(|id| (*id, skins(&s.model, *id, None, z, &|_| true))).collect();
        for i in -14..14 {
            for j in -14..14 {
                let q = middle + P2(f64::from(i) * 17.3 + 0.7, f64::from(j) * 17.1 + 0.9);
                let found = at(&made, q, z);
                let inside = meeting.iter().any(|id| geom::contains(&walls::outline_at(&s.model, *id, z), q));
                assert_eq!(found.len(), usize::from(inside), "{what}: {q:?} at {z}: {found:?}");
                for (id, skins) in plan.iter().filter_map(|(id, k)| Some((*id, k.as_ref()?))) {
                    let layers = s.model.type_layers("wall", &s.model.wall(id).unwrap().type_name);
                    let there: Vec<_> = skins.rings.iter().filter(|(_, r)| geom::contains(r, q)).collect();
                    let there: Vec<_> = there.iter().map(|(k, _)| (id, layers[*k].material.as_str())).collect();
                    let found: Vec<_> = found.iter().filter(|(o, _)| *o == id).copied().collect();
                    assert_eq!(found, there, "{what}: {q:?} at {z}");
                }
            }
        }
    }
}

#[test]
fn a_stronger_core_runs_through_the_other_walls_skins_in_3d() {
    let (s, host, stem) = tee(3000.0);
    let made = made(&s);
    for z in [10.0, 1500.0, 2990.0] {
        assert_eq!(at(&made, P2(3000.3, -100.0), z), [(stem, "Partition block")]);
        assert_eq!(at(&made, P2(3000.3, 0.0), z), [(host, "Block")]);
        assert_eq!(at(&made, P2(3300.3, -100.0), z), [(host, "Wool")]);
    }
    as_in_plan(&s, &[host, stem], P2(3000.0, -50.0), &[10.0, 1500.0, 2990.0], "a tee");
}

#[test]
fn changing_intersection_groups_refreshes_cached_wall_joins() {
    let (mut s, host, stem) = tee(3000.0);
    let m = s.model_mut();
    let index = walls::Index::new(m);
    let layer = m.project_layer(host);
    let strata = |m: &openarchistudio_core::model::Model| walls::run_on::strata_kept(m, stem, Some(&index));
    let joined = strata(m);
    assert!(!joined.is_empty());
    assert!(std::sync::Arc::ptr_eq(&joined, &strata(m)));
    let lines = walls::layer_lines_kept(m, stem);
    m.project_layers.catalogue.combinations.entry(0).or_default().set_intersection_group(layer, 0);
    assert!(strata(m).is_empty());
    assert_eq!(*walls::layer_lines_kept(m, stem), walls::layer_lines(m, stem));
    assert!(!std::sync::Arc::ptr_eq(&lines, &walls::layer_lines_kept(m, stem)));
    m.project_layers.catalogue.combinations.entry(0).or_default().set_intersection_group(layer, 1);
    assert!(!strata(m).is_empty());
}

#[test]
fn only_as_high_as_the_other_wall_stands() {
    let (s, host, stem) = tee(1200.0);
    let made = made(&s);
    assert_eq!(at(&made, P2(3000.3, -100.0), 1100.0), [(stem, "Partition block")]);
    assert_eq!(at(&made, P2(3000.3, -100.0), 1300.0), [(host, "Wool")]);
    as_in_plan(&s, &[host, stem], P2(3000.0, -50.0), &[600.0, 1190.0, 1210.0, 2500.0], "a low partition");
}

#[test]
fn corners_and_crossings_leave_no_gap_and_no_overlap() {
    let mut s = project();
    let a = wall(&mut s, "Outer", [0.0, 0.0], [4000.0, 0.0], 3000.0);
    let b = wall(&mut s, "Inner", [0.0, 0.0], [0.0, -4000.0], 2000.0);
    as_in_plan(&s, &[a, b], P2(0.0, 0.0), &[1000.0, 2500.0], "a corner");
    let mut s = project();
    let a = wall(&mut s, "Outer", [0.0, 0.0], [6000.0, 0.0], 3000.0);
    let b = wall(&mut s, "Inner", [3000.0, -3000.0], [3000.0, 3000.0], 2000.0);
    as_in_plan(&s, &[a, b], P2(3000.0, 0.0), &[1000.0, 2500.0], "a crossing");
}

#[test]
fn a_window_beside_a_join_keeps_the_layers_round_it() {
    let (mut s, host, stem) = tee(3000.0);
    s.execute("window", &json!({"at": [4000, 0], "type": s.model.types.window.keys().next().unwrap()})).unwrap();
    s.execute("door", &json!({"at": [3000, -1500], "type": "Single 800 x 2100"})).unwrap();
    as_in_plan(&s, &[host, stem], P2(3000.0, -50.0), &[100.0, 1500.0, 2900.0], "beside openings");
}

/// The line down the partition and across the host.
fn section_of(s: &mut Session) -> Id {
    s.execute("section", &json!({"start": [3000, -2000], "end": [3000, 1000]})).unwrap()["id"].as_u64().unwrap() as Id
}

/// What a section fills last at a point of its plane.
fn filled(d: &Drawing, along: f64, z: f64) -> Option<Id> {
    let (x, y) = d.view.px(P2(along, z));
    let q = P2(f64::from(x), f64::from(y));
    d.prims.iter().zip(&d.owners).rev().find_map(|(p, owner)| match p {
        Prim::Fill { rings, .. }
            if rings.iter().any(|r| geom::contains(&r.iter().map(|p| P2(f64::from(p.0), f64::from(p.1))).collect::<Vec<_>>(), q)) =>
        {
            *owner
        }
        _ => None,
    })
}

#[test]
fn a_section_cuts_the_join_as_a_plan_does() {
    let (mut s, host, stem) = tee(1200.0);
    let id = section_of(&mut s);
    let view = section_fit(&s.model, id, 1200, 1000);
    let d = section(&s.model, id, view);
    // The host's faces are 1845 and 2155 along the line; its wool from 1860 to 1940.
    assert_eq!((filled(&d, 1700.0, 600.0), filled(&d, 1900.0, 600.0), filled(&d, 2000.0, 600.0)), (Some(stem), Some(stem), Some(host)));
    assert_eq!(filled(&d, 1900.0, 1500.0), Some(host), "over the partition the wool is whole");
    let before = rgba(&d, None).unwrap();
    s.execute("material", &json!({"name": "Partition block", "building": {"priority": 50}})).unwrap();
    let after = section(&s.model, id, view);
    assert_eq!(filled(&after, 1900.0, 600.0), Some(host));
    assert!(before != rgba(&after, None).unwrap(), "a priority changes the section");
}

#[test]
fn a_section_box_cuts_the_join_as_a_plan_does() {
    let (s, host, stem) = tee(3000.0);
    let look = Look::of_3d(&s.model).with_section_box(Some(([-9000.0; 3], [9000.0, 9000.0, 1000.0])));
    let caps = CapSource::new(&s.model).caps(&s.model, &look, (100.0, Detail::Fine));
    let owner = |q: P2| {
        let on = |t: &&view3d::CapTri| geom::contains(&t.p.map(|p| P2(p[0], p[1])), q) && t.p.iter().all(|p| (p[2] - 1000.0).abs() < 0.1);
        caps.tris.iter().find(on).map(|t| t.owner)
    };
    assert_eq!((owner(P2(3001.3, -100.7)), owner(P2(3001.3, 10.7)), owner(P2(3301.3, -100.7))), (Some(stem), Some(host), Some(host)));
}

#[test]
fn walls_under_a_slope_join_up_to_it() {
    let (mut s, host, stem) = tee(3000.0);
    let level = s.model.levels()[0].0;
    let boundary = json!([[-1000, -4000], [7000, -4000], [7000, 1000], [-1000, 1000]]);
    let roof = s.execute("roof", &json!({"level": level, "boundary": boundary, "slope": 10})).unwrap();
    let roof = roof["id"].as_u64().or_else(|| roof["ids"][0].as_u64()).unwrap();
    s.execute("move", &json!({"ids": [roof], "by": [0, 0], "dz": 2200})).unwrap();
    for id in [host, stem] {
        s.execute("modify", &json!({"id": id, "attach_top": roof})).unwrap();
    }
    let made = made(&s);
    assert!(made.iter().any(|(id, _, t)| *id == stem && t.iter().flatten().any(|p| p[1] > -140.0)), "it runs on");
    as_in_plan(&s, &[host, stem], P2(3000.0, -50.0), &[100.0, 1500.0, 2100.0], "under a roof");
}
