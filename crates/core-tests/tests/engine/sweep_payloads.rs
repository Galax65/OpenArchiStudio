//! Payloads for the hostile sweep of the areas whose own tests stay in the core.
use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Id;

fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.execute(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn id_of(v: &Value) -> Id {
    v["id"].as_u64().unwrap_or_else(|| panic!("no id in {v}"))
}

fn ids_of(v: &Value, key: &str) -> Vec<Id> {
    v[key].as_array().unwrap_or_else(|| panic!("no {key} in {v}")).iter().filter_map(Value::as_u64).collect()
}

/// For the hostile sweep (`crate::tests::hostile_params_never_panic_or_break_the_model`): a typed stair of two storeys with a
/// landing, made in `base`; and payloads for the commands that solve, cut, sketch, separate, flip, move and change it,
/// and stairs drawn along paths they can't have.
pub fn stairs(base: &mut Session) -> Vec<(&'static str, Value)> {
    // Up to Level 2 and 3000 over it, so it stands again on Level 2.
    let p = json!({"start": [1000, 1000], "angle": 90, "width": 1000, "type": "Stringers - Closed Risers", "top_level": "Level 2",
        "top_offset": -3000, "multistorey": true, "landings": [{"at": 8, "turn": 180}]});
    let st = base.execute("stair", &p).ok().and_then(|r| r["id"].as_u64()).unwrap_or(0);
    let made =
        matches!(base.model.elements.get(st), Some(openarchistudio_core::model::Element::Stair(s)) if base.model.storeys(s).len() == 2);
    assert!(made, "the sweep's base has a stair of two storeys");
    let seg = |to: Value| json!({"to": to});
    let paths = [
        json!([seg(json!([1e300, 0]))]),
        json!([{"to": [3000, 0], "arc": 1e300}]),
        json!([{"to": [3000, 0], "arc": 339.9}, {"to": [3000.000001, 0], "landing": true}]),
        json!([seg(json!([0, 0]))]),
        json!([{"to": [3000, 0], "landing": true}]),
        json!([{"to": [3000, 0], "winders": 30}, {"to": [3000, 3000], "winders": u32::MAX, "width": -1}]),
        json!([{"to": [3000, 0], "width": 1e-300}, {"to": [3000, 3000], "arc": -340, "width": 1e300}]),
        json!([{"to": [3000, 0]}, {"to": [3000, 3000], "landing": true, "winders": 3}, {"to": [0, 3000], "arc": 5e-324}]),
        json!((1..=201).map(|i| seg(json!([i * 10, 0]))).collect::<Vec<_>>()),
        json!((1..=200).map(|i| seg(json!([(i % 2) * 1000, i]))).collect::<Vec<_>>()),
        json!("x"),
        json!([5, null, {"to": "x"}]),
    ];
    let mut out: Vec<(&'static str, Value)> = Vec::new();
    for path in paths {
        out.push(("stair", json!({"start": [0, 0], "path": path.clone()})));
        out.push(("stair", json!({"start": [0, 0], "path": path.clone(), "spiral": {"radius": 900}, "landings": [{"at": 4, "turn": 90}]})));
        out.push(("modify", json!({"id": st, "path": path})));
    }
    out.extend([
        ("stair_solve", json!({"id": st})),
        ("stair_solve", json!({"id": st, "apply": 1})),
        ("stair_solve", json!({"id": st, "lock": ["risers", "tread", "width", "landings"], "apply": 1e300})),
        ("stair_solve", json!({"id": st, "lock": [], "apply": u32::MAX})),
        ("stair_opening", json!({"id": st})),
        ("stair_opening", json!({"id": st, "headroom": 1e300})),
        ("stair_opening", json!({"id": st, "headroom": 1e-300, "margin": 2000})),
        ("stair_opening", json!({"id": st, "margin": -1})),
        ("stair_sketch", json!({"id": st})),
        ("stair_sketch", json!({"id": st, "back": true})),
        ("stair_sketch", json!({"id": st, "back": "x"})),
        ("stair_storeys", json!({"id": st})),
        ("stair_storeys", json!({"id": st, "ids": [st]})),
        ("stair_check", json!({"ids": [st, st]})),
        ("flip", json!({"ids": [st]})),
        ("flip", json!({"ids": [st, st, 100002]})),
        ("modify", json!({"id": st, "top_offset": -2e5})),
        ("modify", json!({"id": st, "top_offset": -1e300, "multistorey": false})),
        ("modify", json!({"id": st, "base_offset": 1e9, "riser": 1e-9})),
        ("modify", json!({"id": st, "edges": [{"landing": 0, "normal": 90, "by": 1e300}, {"landing": 1e9, "normal": 720, "by": 5}]})),
        ("modify", json!({"id": st, "spiral": {"radius": 1e-300, "sweep": 1e300}})),
        ("modify", json!({"id": st, "sketch": [{"riser": [[0, 0], [1e300, 0]]}, {"riser": [[0, 1], [0, 1]]}]})),
        ("modify", json!({"id": st, "line": "left", "offset": 1e300, "width": 1e-300})),
        ("modify", json!({"id": st, "type": "nope"})),
        ("move", json!({"ids": [st], "by": [9.99e8, 0]})),
        ("rotate", json!({"ids": [st], "about": [0, 0], "angle": 1e300})),
        ("mirror", json!({"ids": [st], "axis": [[0, 0], [1, 1]], "copy": true})),
        ("copy", json!({"ids": [st], "by": [1000, 0]})),
        ("delete", json!({"ids": [st]})),
        // Stringers wider than the stair, and a type taken away from under it.
        ("type", json!({"category": "stair", "name": "Stringers - Closed Risers", "stringer_width": 5000, "stringer_depth": 5000})),
        ("type", json!({"category": "stair", "name": "Stringers - Closed Risers", "landing_stringers": true, "tread_cover": 5000})),
        ("purge", json!({})),
    ]);
    out
}

/// A model group in the sweep's base (walls and a door well away from the rest), and payloads for every group command: as
/// meant, and with what is wrong.
pub fn groups(base: &mut Session) -> Vec<(&'static str, Value)> {
    let w = ids_of(
        &run(base, "wall", json!({"points": [[50000, 0], [54000, 0], [54000, 3000], [58000, 3000]], "top_level": "Level 2"})),
        "ids",
    );
    let d = id_of(&run(base, "door", json!({"at": [52000, 0]})));
    let g = run(base, "create_group", json!({"ids": [w[0], w[1], d], "name": "Sweep"}));
    let gid = id_of(&g);
    vec![
        ("model_group", json!({"type": "Sweep", "at": [60000, 0], "levels": ["Level 1", "Level 2"], "flexible": true})),
        ("model_group", json!({"type": "Sweep", "at": [60000, 0], "angle": 45, "mirrored": true})),
        ("model_group", json!({"type": "Sweep", "at": [1e300, 0], "levels": [null, 5, "x"], "flexible": "yes"})),
        ("model_group", json!({"type": "Sweep", "at": [0, 0], "levels": vec![100000; 500]})),
        ("create_group", json!({"ids": [w[1], d]})),
        ("create_group", json!({"ids": [d]})),
        ("create_group", json!({"ids": [gid]})),
        ("create_group", json!({"ids": [w[2], d, 100000], "only": "model"})),
        ("create_group", json!({"ids": [w[2], 100000], "only": "detail"})),
        ("create_group", json!({"ids": [w[2]], "only": 7})),
        ("exclude_member", json!({"ids": [w[0]]})),
        ("exclude_member", json!({"ids": [gid, d]})),
        ("restore_excluded", json!({"id": gid})),
        ("restore_excluded", json!({"ids": [w[0], u64::MAX]})),
        ("edit_group", json!({"id": gid})),
        ("edit_group", json!({"id": w[0]})),
        ("add_to_group", json!({"ids": [w[2]]})),
        ("remove_from_group", json!({"ids": [d]})),
        ("finish_group", json!({})),
        ("finish_group", json!({"x": 1})),
        ("cancel_group", json!({})),
        ("resolve_group", json!({"fix": "ungroup", "command": "move", "params": {"ids": [w[0]], "by": [0, 100]}})),
        ("resolve_group", json!({"fix": "new_type", "command": "delete", "params": {"ids": [d]}})),
        ("resolve_group", json!({"fix": "new_type", "command": "resolve_group", "params": {"fix": "ungroup"}})),
        ("resolve_group", json!({"fix": 5, "command": [], "params": "x"})),
        ("ungroup", json!({"ids": [gid, w[0]]})),
        ("group_type", json!({"name": "Sweep", "kind": "model", "rename": "Swept"})),
        ("group_type", json!({"name": "Sweep", "kind": "model", "delete": true})),
        ("modify", json!({"id": gid, "flexible": true, "level": "Level 2"})),
        ("modify", json!({"id": gid, "type": "Nope", "members": [], "levels": 5})),
        ("move", json!({"ids": [gid], "by": [1e300, 0]})),
        ("rotate", json!({"ids": [gid], "about": [0, 0], "angle": 33, "copy": true})),
        ("mirror", json!({"ids": [gid], "axis": [[0, 0], [0, 1]]})),
        ("delete", json!({"ids": [gid]})),
        ("move", json!({"ids": [w[0]], "by": [0, 100]})),
    ]
}
