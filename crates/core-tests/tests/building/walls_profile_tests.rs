use openarchistudio_core::engine::Session;
use openarchistudio_core::geom;
use openarchistudio_core::geom::P2;
use openarchistudio_core::walls::profile::*;

fn session(script: &str) -> Session {
    let mut s = Session::new();
    s.script(script).unwrap_or_else(|e| panic!("{e}"));
    s
}

#[test]
fn a_gable_profile_stands_on_its_base_and_peaks_in_the_middle() {
    let mut s = session(r#"wall {"points": [[0, 0], [6000, 0]], "height": 3000}"#);
    s.execute("modify", &serde_json::json!({"id": 100002, "profile": [[[0, 0], [6000, 0], [6000, 3000], [3000, 5000], [0, 3000]]]}))
        .unwrap_or_else(|e| panic!("{e}"));
    let w = s.model.wall(100002).unwrap_or_else(|| panic!("no wall"));
    assert_eq!(stations(w), [0.0, 3000.0, 6000.0]);
    assert_eq!(top_at(w, 3000.0).map(f64::round), Some(5000.0));
    assert_eq!(top_at(w, 1500.0).map(f64::round), Some(4000.0));
    assert_eq!((s.model.base_z(w), s.model.top_z(w)), (0.0, 5000.0));
    // Its prisms: either side of the peak, sloping up to it.
    let prisms = openarchistudio_core::walls::prisms(&s.model, 100002, true);
    assert_eq!(prisms.len(), 2, "{prisms:?}");
    for p in &prisms {
        assert!((p.top.at(P2(3000.0, 0.0)) - 5000.0).abs() < 1e-6);
    }
    // A plan at 4000 cuts only its middle: 1500 to 4500 along it.
    assert_eq!(spans_at_height(w, 4000.0), [(1500.0, 4500.0)]);
}

#[test]
fn a_profile_with_a_hole_and_a_window_leaves_both_open() {
    let mut s = session(
        r#"wall {"points": [[0, 0], [8000, 0]], "height": 3000}
               window {"wall": 100002, "offset": 6000}"#,
    );
    s.execute(
            "modify",
            &serde_json::json!({"id": 100002, "profile": [[[0, 0], [8000, 0], [8000, 4000], [0, 4000]], [[1000, 1000], [2000, 1000], [2000, 2000], [1000, 2000]]]}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let prisms = openarchistudio_core::walls::prisms(&s.model, 100002, true);
    let volume: f64 = prisms.iter().map(|p| geom::area(&p.ring).abs() * (p.top.at(p.ring[0]) - p.bottom.at(p.ring[0]))).sum();
    // 8 m by 4 m by 200 mm, less the 1 m square hole and the 1200 x 1500 window.
    let whole = 8000.0 * 4000.0 * 200.0;
    let expected = whole - 1000.0 * 1000.0 * 200.0 - 1200.0 * 1500.0 * 200.0;
    assert!((volume - expected).abs() < 1.0, "{volume} {expected}");
}

#[test]
fn a_profile_must_fit_its_wall() {
    let mut s = session(r#"wall {"points": [[0, 0], [6000, 0]], "height": 3000}"#);
    let short = serde_json::json!({"id": 100002, "profile": [[[0, 0], [5000, 0], [5000, 3000], [0, 3000]]]});
    let e = s.execute("modify", &short).err().unwrap_or_default();
    assert!(e.contains("both its ends"), "{e}");
    let raised = serde_json::json!({"id": 100002, "profile": [[[0, 500], [6000, 500], [6000, 3000], [0, 3000]]]});
    let e = s.execute("modify", &raised).err().unwrap_or_default();
    assert!(e.contains("base"), "{e}");
    let mut c = session(r#"wall {"points": [[0, 0], [6000, 0]], "height": 3000, "arc": 90}"#);
    let e = c.execute("modify", &serde_json::json!({"id": 100002, "profile": [[[0, 0], [6000, 0], [6000, 3000], [0, 3000]]]}));
    assert!(e.is_err());
}
