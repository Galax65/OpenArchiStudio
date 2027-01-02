//! Where a slab meets a wall, each layer of one against each of the other: the building material of higher priority goes through,
//! and the slab at a tie, as Archicad's composites do. The sizes are round, so every volume is worked out by hand.

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::render;
use openarchistudio_core::view3d;
use openarchistudio_core::walls;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Wall: render 300 (100 mm), wool 200 (100), block 670 (200). Slab: tile 310 (50), screed 470 (50), concrete 850 (200). The wall
/// is 4 m long and 6 high, its exterior face 200 mm north of its line; the slab, top at 3 m, comes from the south to that face.
fn junction() -> (Session, Id, Id) {
    let mut s = Session::new();
    for (name, priority) in [("Render", 300), ("Wool", 200), ("Block", 670), ("Tile", 310), ("Topping", 470), ("Cast", 850)] {
        run(&mut s, "material", json!({"name": name, "color": [180, 180, 180], "density": 1000, "building": {"priority": priority}}));
    }
    let layer =
        |function: &str, material: &str, thickness: f64| json!({"function": function, "material": material, "thickness": thickness});
    let wall = json!([layer("finish", "Render", 100.), layer("thermal", "Wool", 100.), layer("structure", "Block", 200.)]);
    run(&mut s, "type", json!({"category": "wall", "name": "W", "layers": wall}));
    let slab = json!([layer("finish", "Tile", 50.), layer("substrate", "Topping", 50.), layer("structure", "Cast", 200.)]);
    run(&mut s, "type", json!({"category": "floor", "name": "F", "layers": slab}));
    let level = s.model.levels()[0].0;
    let wall = json!({"points": [[0, 0], [4000, 0]], "height": 6000, "level": level, "type": "W", "location": "centre"});
    let wall = run(&mut s, "wall", wall)["ids"][0].as_u64().unwrap() as Id;
    let outline = json!([[0, -3000], [4000, -3000], [4000, 200], [0, 200]]);
    let floor = run(&mut s, "floor", json!({"boundary": outline, "level": level, "offset": 3000, "type": "F"}));
    let floor = floor["id"].as_u64().or_else(|| floor["ids"][0].as_u64()).unwrap() as Id;
    (s, wall, floor)
}

fn volume(s: &Session, id: Id) -> f64 {
    s.model.quantities(id).unwrap().volume / 1e9
}

fn near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() < 1e-6, "{what}: {got} m3, not {want}");
}

const WALL: f64 = 4.0 * 6.0 * 0.4;
const FLOOR: f64 = 4.0 * 3.2 * 0.3;
/// What the slab takes of the wall: the concrete all of it, tile and screed its render and its wool.
const FROM_WALL: f64 = 4.0 * (0.2 * 0.4 + 0.1 * 0.2);
/// What the wall takes of the slab: its block, tile and screed.
const FROM_FLOOR: f64 = 4.0 * 0.1 * 0.2;

#[test]
fn each_layer_of_a_slab_goes_through_the_weaker_layers_of_a_wall() {
    let (s, wall, floor) = junction();
    near(volume(&s, wall), WALL - FROM_WALL, "wall");
    near(volume(&s, floor), FLOOR - FROM_FLOOR, "slab");
    let prisms = walls::prisms(&s.model, wall, true).iter().map(walls::prism_volume).sum::<f64>() / 1e9;
    near(prisms, WALL - FROM_WALL, "the wall's solid");
}

#[test]
fn the_junction_follows_the_priorities_and_undo() {
    let (mut s, wall, floor) = junction();
    // Wool over everything runs on through the concrete, tile and screed.
    run(&mut s, "material", json!({"name": "Wool", "building": {"priority": 900}}));
    near(volume(&s, wall), WALL - 4.0 * (0.2 * 0.3 + 0.1 * 0.1), "wall");
    near(volume(&s, floor), FLOOR - 4.0 * (0.3 * 0.1 + 0.1 * 0.2), "slab");
    run(&mut s, "undo", json!({}));
    near(volume(&s, wall), WALL - FROM_WALL, "wall");
    // A tie is the slab's.
    run(&mut s, "material", json!({"name": "Topping", "building": {"priority": 670}}));
    near(volume(&s, floor), FLOOR - 4.0 * 0.05 * 0.2, "slab");
    near(volume(&s, wall), WALL - 4.0 * (0.25 * 0.4 + 0.05 * 0.2), "wall");
}

#[test]
fn a_layer_of_no_building_material_keeps_out_of_it() {
    let (mut s, wall, floor) = junction();
    run(&mut s, "material", json!({"name": "Paint", "color": [1, 2, 3]}));
    let layers = json!([{"function": "finish", "material": "Paint", "thickness": 100}, {"function": "thermal", "material": "Wool", "thickness": 100},
                        {"function": "structure", "material": "Block", "thickness": 200}]);
    run(&mut s, "type", json!({"category": "wall", "name": "W", "layers": layers}));
    near(volume(&s, wall), WALL - 4.0 * (0.2 * 0.3 + 0.1 * 0.1), "wall");
    near(volume(&s, floor), FLOOR - FROM_FLOOR, "slab");
}

#[test]
fn a_single_layer_meets_a_composite_either_way_round() {
    let (mut s, wall, floor) = junction();
    let one = |material: &str, thickness: f64| json!([{"function": "structure", "material": material, "thickness": thickness}]);
    run(&mut s, "type", json!({"category": "floor", "name": "F", "layers": one("Topping", 300.)}));
    near(volume(&s, wall), WALL - 4.0 * 0.3 * 0.2, "wall of layers");
    near(volume(&s, floor), FLOOR - 4.0 * 0.3 * 0.2, "slab of one");
    // The block now stops halfway up the slab. Its entire top is still visible.
    run(&mut s, "modify", json!({"id": wall, "height": 2850}));
    let take = run(&mut s, "takeoff", json!({"categories": ["floors"], "by": "material"}));
    near(take["rows"][0]["volume_m3"].as_f64().unwrap(), FLOOR - 4.0 * 0.15 * 0.2, "single layer over a low wall");
    let (mut s, wall, floor) = junction();
    run(&mut s, "type", json!({"category": "wall", "name": "W", "layers": one("Block", 400.)}));
    near(volume(&s, wall), WALL - 4.0 * 0.2 * 0.4, "wall of one");
    near(volume(&s, floor), FLOOR - 4.0 * 0.1 * 0.4, "slab of layers");
}

#[test]
fn a_level_wall_takes_a_wedge_out_of_the_sloping_screed() {
    let (mut s, wall, floor) = junction();
    run(&mut s, "modify", json!({"id": wall, "height": 2950}));
    run(&mut s, "modify", json!({"id": floor, "slope": 3, "arrow": [[0, 0], [4000, 0]]}));
    // At the low end the block reaches 50 mm below the surface. The two
    // finishes rise past it after just under a metre, leaving a triangular cut.
    let angle = 3.0_f64.to_radians();
    let height = 0.1 / angle.cos() - 0.05;
    let wedge = 0.2 * height * (height / angle.tan()) / 2.0;
    let want = FLOOR / angle.cos() - wedge;
    near(volume(&s, floor), want, "sloping slab");
    let rows = openarchistudio_core::crosscheck::ours(&s.model);
    let value = |name| rows.iter().find(|r| r.id == floor && r.quantity == name).unwrap().value;
    near(value("volume_m3"), want, "crosscheck volume");
    near(value("area_m2"), 4.0 * 3.2 / angle.cos(), "crosscheck surface");
}

#[test]
fn a_takeoff_counts_what_is_left_of_each_layer() {
    let (mut s, _, _) = junction();
    let t = run(&mut s, "takeoff", json!({"categories": ["walls", "floors"], "by": "material"}));
    let rows: BTreeMap<String, f64> = t["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["material"].as_str().unwrap().to_string(), r["volume_m3"].as_f64().unwrap()))
        .collect();
    for (material, want) in [
        ("Render", 4.0 * 0.1 * (6.0 - 0.3)),
        ("Wool", 4.0 * 0.1 * (6.0 - 0.3)),
        ("Block", 4.0 * 0.2 * (6.0 - 0.2)),
        ("Tile", 4.0 * 0.05 * (3.2 - 0.2)),
        ("Topping", 4.0 * 0.05 * (3.2 - 0.2)),
        ("Cast", 4.0 * 0.2 * 3.2),
    ] {
        assert!((rows[material] - want).abs() < 1e-3, "{material}: {} m3, not {want}", rows[material]);
    }
}

#[test]
fn the_3d_view_shows_what_is_left_of_each_layer() {
    let (s, _, floor) = junction();
    let mut of: BTreeMap<usize, f64> = BTreeMap::new();
    let solids = view3d::solids(&s.model).into_iter().filter(|x| x.owner() == floor);
    for (solid, layer) in solids.flat_map(|x| view3d::layered_with(&s.model, x)) {
        // The signed volume of its closed triangles.
        let v: f64 = solid
            .triangles()
            .iter()
            .map(|[a, b, c]| {
                let n = [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]];
                (a[0] * n[0] + a[1] * n[1] + a[2] * n[2]) / 6.0
            })
            .sum();
        *of.entry(layer.unwrap()).or_default() += v.abs() / 1e9;
    }
    near(of[&0], 4.0 * 0.05 * 3.0, "tile");
    near(of[&1], 4.0 * 0.05 * 3.0, "screed");
    near(of[&2], 4.0 * 0.2 * 3.2, "concrete");
}

#[test]
fn ifc_carries_the_volumes_of_the_junction() {
    let (s, _, _) = junction();
    let text = openarchistudio_core::ifc::export(&s.model);
    let volumes: Vec<f64> = text
        .lines()
        .filter(|l| l.contains("IFCQUANTITYVOLUME('NetVolume'"))
        .filter_map(|l| l.split(',').rev().find_map(|x| x.trim_end_matches([')', ';']).parse().ok()))
        .collect();
    for want in [WALL - FROM_WALL, FLOOR - FROM_FLOOR] {
        assert!(volumes.iter().any(|v| (v - want).abs() < 1e-3), "{want} isn't among {volumes:?}");
    }
}

/// Each layer's cut is a colour of its own: a section in it, and the material at a point of it (along the section, height).
#[test]
fn a_section_cuts_each_layer_where_it_still_is() {
    let colours = [
        ("Render", [200, 0, 0]),
        ("Wool", [0, 200, 0]),
        ("Block", [0, 0, 200]),
        ("Tile", [200, 200, 0]),
        ("Topping", [0, 200, 200]),
        ("Cast", [200, 0, 200]),
    ];
    for slope in [0.0_f64, 3.0] {
        let (mut s, _, floor) = junction();
        for (name, [r, g, b]) in colours {
            let colour = format!("#{r:02x}{g:02x}{b:02x}");
            run(&mut s, "material", json!({"name": name, "cut": "none", "cut_background": "solid", "cut_background_color": colour}));
        }
        if slope > 0.0 {
            run(&mut s, "modify", json!({"id": floor, "slope": slope, "arrow": [[0, 0], [0, 3000]]}));
        }
        let id = run(&mut s, "section", json!({"start": [1500, 700], "end": [1500, -700], "depth": 300}))["id"].as_u64().unwrap() as Id;
        run(&mut s, "detail", json!({"view": id, "detail": "fine"}));
        run(&mut s, "scale", json!({"view": id, "scale": 20}));
        // Near enough for the thin layers to show what they are cut in.
        let view = render::View { cx: 800.0, cy: 2850.0, scale: 1.0, ..render::section_fit(&s.model, id, 1600, 1600) };
        let picture = tiny_skia::Pixmap::decode_png(&render::section_png(&s.model, id, view).unwrap()).unwrap();
        let (w, pixels) = (i64::from(picture.width()), picture.data());
        // The most common of the layers' colours round the point: lines between layers are drawn in ink.
        let at = |y: f64, z: f64| {
            let (px, py) = view.px(P2(700.0 - y, z + slope.to_radians().tan() * y));
            let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
            for (dx, dy) in (-3..=3).flat_map(|x| (-3..=3).map(move |y| (x, y))) {
                let i = ((py as i64 + dy) * w + px as i64 + dx) as usize * 4;
                let near = |c: [i32; 3]| (0..3).all(|k| (i32::from(pixels[i + k]) - c[k]).abs() < 40);
                if let Some((name, _)) = colours.iter().find(|(_, c)| near(*c)) {
                    *seen.entry(name).or_default() += 1;
                }
            }
            seen.into_iter().max_by_key(|(_, n)| *n).map_or("", |(name, _)| name)
        };
        for (what, y, z, want) in [
            ("the tile in the room", -500.0, 2975.0, "Tile"),
            ("the screed in the room", -500.0, 2925.0, "Topping"),
            ("the slab in the room", -500.0, 2800.0, "Cast"),
            ("the block over the slab", -100.0, 2975.0, "Block"),
            ("the block beside the screed", -100.0, 2925.0, "Block"),
            ("the top of the slab under the block", -100.0, 2880.0, "Cast"),
            ("the middle of the slab under the block", -100.0, 2800.0, "Cast"),
            ("the foot of the slab under the block", -100.0, 2725.0, "Cast"),
            ("the slab through the wool", 50.0, 2800.0, "Cast"),
            ("the slab through the render", 150.0, 2800.0, "Cast"),
            ("the tile through the wool", 50.0, 2975.0, "Tile"),
            ("the screed through the render", 150.0, 2925.0, "Topping"),
            ("the wool under the slab", 50.0, 2500.0, "Wool"),
        ] {
            assert_eq!(at(y, z), want, "{what}, slope {slope}");
        }
    }
}

/// The walls' and the slab's volumes together, and what the layers of both come to in a takeoff.
fn together(s: &mut Session, ids: &[Id]) -> (f64, f64) {
    let t = run(s, "takeoff", json!({"categories": ["walls", "floors"], "by": "material"}));
    let layers = t["rows"].as_array().unwrap().iter().filter_map(|r| r["volume_m3"].as_f64()).sum();
    (ids.iter().map(|&id| volume(s, id)).sum(), layers)
}

#[test]
fn whatever_the_shape_nothing_is_left_empty_or_counted_twice() {
    let slab = |more: Value| {
        let mut p = json!({"boundary": [[-1000, -3000], [5000, -3000], [5000, 200], [-1000, 200]], "offset": 3000, "type": "F"});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    type Case = (&'static str, Vec<(&'static str, Value)>, Value);
    let wall = |points: Value| ("wall", json!({"points": points, "height": 6000, "type": "W", "location": "centre"}));
    let cases: Vec<Case> = vec![
        ("level", vec![wall(json!([[0, 0], [4000, 0]]))], slab(json!({}))),
        ("the slab stops in the wool", vec![wall(json!([[0, 50], [4000, 50]]))], slab(json!({}))),
        ("the other way round", vec![wall(json!([[4000, 0], [0, 0]]))], slab(json!({}))),
        ("sloped", vec![wall(json!([[0, 0], [4000, 0]]))], slab(json!({"slope": 10, "arrow": [[0, -3000], [0, 0]]}))),
        ("sloped along", vec![wall(json!([[0, 0], [4000, 0]]))], slab(json!({"slope": 10, "arrow": [[0, 0], [4000, 0]]}))),
        (
            "the wall ends in a slope",
            vec![("wall", json!({"points": [[0, 0], [4000, 0]], "height": 2850, "type": "W", "location": "centre"}))],
            slab(json!({"slope": 3, "arrow": [[0, 0], [4000, 0]]})),
        ),
        (
            "curved",
            vec![("wall", json!({"points": [[0, -500], [4000, -500]], "arc": 60, "height": 6000, "type": "W", "location": "centre"}))],
            slab(json!({})),
        ),
        ("a window over it", vec![wall(json!([[0, 0], [4000, 0]])), ("window", json!({"at": [2000, 0], "sill": 2500}))], slab(json!({}))),
        (
            "a hole by the wall",
            vec![wall(json!([[0, 0], [4000, 0]]))],
            slab(json!({"openings": [[[1000, -1000], [2000, -1000], [2000, 50], [1000, 50]]]})),
        ),
    ];
    for (name, made, floor) in cases {
        let total = |one: bool| {
            let (mut s, a, b) = junction();
            run(&mut s, "delete", json!({"ids": [a, b]}));
            if one {
                let layer = |m: &str, t: f64| json!([{"function": "structure", "material": m, "thickness": t}]);
                run(&mut s, "type", json!({"category": "wall", "name": "W", "layers": layer("Block", 400.)}));
                run(&mut s, "type", json!({"category": "floor", "name": "F", "layers": layer("Cast", 300.)}));
            }
            for (command, p) in &made {
                run(&mut s, command, p.clone());
            }
            run(&mut s, "floor", floor.clone());
            let all = s.model.elements.iter();
            let ids: Vec<Id> = all.filter(|(_, e)| matches!(e.category(), "wall" | "floor")).map(|(id, _)| *id).collect();
            assert_eq!(ids.len(), 2, "{name}");
            together(&mut s, &ids)
        };
        let (want, got) = (total(true), total(false));
        assert!((got.0 - want.0).abs() < 1e-4, "{name}: {} m3 in layers, {} whole", got.0, want.0);
        assert!((got.1 - got.0).abs() < 2e-3, "{name}: the layers come to {} m3 of {}", got.1, got.0);
    }
}
