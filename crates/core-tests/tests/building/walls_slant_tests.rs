use openarchistudio_core::engine::Session;
use openarchistudio_core::walls::slant::*;

fn session(script: &str) -> Session {
    let mut s = Session::new();
    s.script(script).unwrap_or_else(|e| panic!("{e}"));
    s
}

fn extent(pieces: &[Piece]) -> (P3, P3) {
    pieces.iter().flatten().flatten().fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    })
}

/// The volume a closed mesh holds, by the divergence theorem.
fn volume(tris: &[[P3; 3]]) -> f64 {
    tris.iter()
        .map(|[a, b, c]| {
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
        })
        .sum()
}

#[test]
fn a_slanted_wall_leans_toward_its_exterior_and_keeps_its_volume() {
    // East along y = 0, so its exterior is north (its left): leaning 30°, 3000 high, its top is 1732 mm north.
    let s = session(r#"wall {"points": [[0, 0], [4000, 0]], "height": 3000, "slant": 30}"#);
    let pieces = pieces(&s.model, 100002, true, None);
    assert_eq!(pieces.len(), 1);
    let (lo, hi) = extent(&pieces);
    let lean = 3000.0 * 30f64.to_radians().tan();
    let wide = 200.0 / 30f64.to_radians().cos();
    assert!((lo[1] + wide / 2.0).abs() < 1e-6 && (hi[1] - (lean + wide / 2.0)).abs() < 1e-6, "{lo:?} {hi:?}");
    assert!((lo[2]).abs() < 1e-9 && (hi[2] - 3000.0).abs() < 1e-9);
    // A parallelogram across it: as much as the upright wall of the same thickness along the slope.
    let v = volume(&pieces[0]);
    assert!((v - 4000.0 * 3000.0 * wide).abs() < 1.0, "{v}");
    // Upright, it has no pieces of its own: it is prisms.
    let upright = session(r#"wall {"points": [[0, 0], [4000, 0]], "height": 3000}"#);
    assert!(openarchistudio_core::walls::slant::pieces(&upright.model, 100002, true, None).is_empty());
}

#[test]
fn a_window_cuts_a_slanted_wall_through_its_lean() {
    let s = session(
        r#"wall {"points": [[0, 0], [6000, 0]], "height": 3000, "slant": -20}
               window {"wall": 100002, "offset": 3000}"#,
    );
    let pieces = pieces(&s.model, 100002, true, None);
    // Either side of it, under it and over it.
    assert_eq!(pieces.len(), 4, "{}", pieces.len());
    let whole = openarchistudio_core::walls::slant::pieces(&s.model, 100002, false, None);
    let less: f64 = pieces.iter().map(|p| volume(p)).sum();
    assert!(less < volume(&whole[0]) - 1e5);
}

#[test]
fn slanted_walls_meet_in_a_mitre_at_every_height() {
    // Two walls leaning out at a square corner: their faces meet on the corner's diagonal at the base and at the top.
    let s = session(
        r#"wall {"points": [[4000, 0], [0, 0]], "height": 3000, "slant": 15}
               wall {"points": [[0, 0], [0, 4000]], "height": 3000, "slant": 15}"#,
    );
    for id in [100002, 100003] {
        let p = pieces(&s.model, id, true, None);
        let corner: Vec<&P3> = p.iter().flatten().flatten().filter(|q| (q[0] - q[1]).abs() < 1e-6 && q[0] < 0.0).collect();
        assert!(!corner.is_empty(), "{id}: its mitre lies on the diagonal");
        assert!(corner.iter().any(|q| (q[2] - 3000.0).abs() < 1e-9), "{id}: up to its top");
    }
}

#[test]
fn a_curved_slanted_wall_attached_top_and_bottom_is_a_cone_between_them() {
    let mut s = session(r#"wall {"points": [[-3000, 0], [3000, 0]], "arc": 180, "height": 3000, "slant": 10}"#);
    let wall = 100002;
    let square = serde_json::json!([[-5000, -5000], [5000, -5000], [5000, 5000], [-5000, 5000]]);
    let mut slab = |offset: f64| {
        let made = s.execute("floor", &serde_json::json!({"boundary": square, "offset": offset})).unwrap_or_else(|e| panic!("{e}"));
        made["id"].as_u64().unwrap_or_else(|| panic!("{made}"))
    };
    let (under, over) = (slab(300.0), slab(2600.0));
    s.execute("modify", &serde_json::json!({"id": wall, "attach_base": under, "attach_top": over})).unwrap_or_else(|e| panic!("{e}"));
    let p = pieces(&s.model, wall, true, None);
    assert!(p.len() > 30, "chords along the arc: {}", p.len());
    let (lo, hi) = extent(&p);
    // On the lower slab's top, under the upper one's underside.
    assert!((lo[2] - 300.0).abs() < 1e-6 && hi[2] < 2600.0 - 1.0 && hi[2] > 2000.0, "{lo:?} {hi:?}");
    // Its exterior is to its left, toward the arc's centre: leaning in, its top is a smaller circle.
    let r = |q: &&P3| (q[0] * q[0] + q[1] * q[1]).sqrt();
    let top: Vec<f64> = p.iter().flatten().flatten().filter(|q| (q[2] - hi[2]).abs() < 1e-6).map(|q| r(&q)).collect();
    let bottom: Vec<f64> = p.iter().flatten().flatten().filter(|q| (q[2] - lo[2]).abs() < 1e-6).map(|q| r(&q)).collect();
    let max = |v: &[f64]| v.iter().copied().fold(f64::MIN, f64::max);
    assert!(max(&top) < max(&bottom) - 300.0, "{} {}", max(&top), max(&bottom));
}
