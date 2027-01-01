//! Opening surrounds in the hostile sweep; what they draw is tested in `views/opening_surround_tests.rs`.

use openarchistudio_core::engine::Session;
use serde_json::{Value, json};

/// For the hostile sweep (`tests::hostile_params_never_panic_or_break_the_model`): a wall of layers with a window whose type has a
/// surround, made in `base`; and payloads for the surround's commands with their real keys.
pub(crate) fn sweep_payloads(base: &mut Session) -> Vec<(&'static str, Value)> {
    let layer = |f: &str, t: f64| json!({"function": f, "material": "Concrete", "thickness": t});
    let layers = [layer("finish", 20.0), layer("thermal", 120.0), layer("structure", 250.0), layer("finish", 20.0)];
    let _ = base.execute("type", &json!({"category": "wall", "name": "Sweep coat", "layers": layers}));
    let _ = base.execute("type", &json!({"category": "window", "name": "Sweep window", "width": 1200, "height": 1500, "sill": 900}));
    let lintel = json!({"material": "Concrete", "height": 200, "bearing": 250});
    let _ = base.execute(
        "type",
        &json!({"category": "opening surround", "name": "Sweep", "outside": {"layers": 2}, "inside": {"layers": 1}, "lintel": lintel}),
    );
    let wall = base
        .execute("wall", &json!({"points": [[0, -9000], [6000, -9000]], "type": "Sweep coat", "height": 3000}))
        .map_or(Value::Null, |r| r["ids"][0].clone());
    let window = base
        .execute("window", &json!({"wall": wall, "offset": 3000, "type": "Sweep window", "surround": "Sweep"}))
        .map_or(Value::Null, |r| r["id"].clone());
    let ty = |v: Value| {
        let mut t = json!({"category": "opening surround", "name": "Sweep"});
        t.as_object_mut().into_iter().for_each(|o| o.extend(v.as_object().cloned().unwrap_or_default()));
        ("type", t)
    };
    let side = |v: Value| ty(json!({"outside": v, "inside": v}));
    let lintel = |v: Value| ty(json!({"lintel": v}));
    vec![
        ("opening_surround", json!({"category": "window", "type": "Sweep window", "surround": "Sweep"})),
        ("opening_surround", json!({"category": "window", "type": "Sweep window", "surround": null})),
        ("opening_surround", json!({"category": "window", "type": "Nope", "surround": "Sweep"})),
        ("opening_surround", json!({"category": "wall", "type": "Sweep coat", "surround": "Sweep"})),
        ("opening_surround", json!({"object": "Nope", "variant": 5, "surround": "Sweep"})),
        ("opening_surround", json!({"surround": 5})),
        side(json!({"layers": 64})),
        side(json!({"layers": 1e18})),
        side(json!({"layers": -1})),
        side(json!({"layers": 3, "thicknesses": [1e6, 0, null], "depth": 1e6})),
        side(json!({"layers": 2, "thicknesses": [1e300], "depth": -1})),
        side(json!({"layers": 2, "thicknesses": [5e-324, 1e-9], "depth": 5e-324})),
        side(json!({"layers": 1, "thicknesses": vec![1; 10_000]})),
        side(json!(null)),
        side(json!("x")),
        lintel(json!(null)),
        lintel(json!({"height": 1e9, "bearing": 1e9})),
        lintel(json!({"height": 1, "bearing": 0, "depth": 1})),
        lintel(json!({"height": 1e300, "bearing": -1, "depth": 0})),
        lintel(json!({"material": "Nope", "height": 200, "bearing": 200})),
        ty(json!({"head": true, "fixed_hole": true})),
        ty(json!({"head": true, "inner_reveal": {"widen": 60}, "lintel": {"height": 200, "bearing": 200}})),
        ty(json!({"head": true, "inner_reveal": {"widen": 1e9, "shape": "straight"}})),
        ty(json!({"inner_reveal": {"widen": 1e300}})),
        ty(json!({"head": true, "fixed_hole": true, "outside": {"layers": 2, "thicknesses": [599.9999, 0.00005]}})),
        ty(
            json!({"outer_sill": {"thickness": 30, "overhang": 40, "sides": 50, "slope": 5}, "inner_sill": {"thickness": 1e9, "sides": 1e9}}),
        ),
        ty(json!({"outer_sill": {"thickness": 1, "overhang": 1e9, "slope": 100}, "inner_sill": {"thickness": 1e300}})),
        ty(json!({"outer_sill": {"thickness": 30, "slope": -1, "material": "Nope"}, "inner_sill": 5})),
        ("modify", json!({"id": window, "surround": "Nope"})),
        ("modify", json!({"id": window, "surround": 5})),
        ("modify", json!({"id": window, "surround": "", "frame_offset": 1e300})),
        ("modify", json!({"id": window, "frame_offset": 5000})),
        ("modify", json!({"id": wall, "arc": 90})),
        ("modify", json!({"id": wall, "slant": 30})),
        ("modify", json!({"id": wall, "height": 1200})),
        ("modify", json!({"id": wall, "start": [2900, -9000]})),
        ("rename_type", json!({"category": "opening surround", "type": "Sweep", "name": "Window"})),
        ("delete_type", json!({"category": "opening surround", "type": "Sweep"})),
        ("delete_type", json!({"category": "window", "type": "Sweep window"})),
    ]
}
