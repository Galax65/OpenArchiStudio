use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use std::f64::consts::PI;

fn session(script: &str) -> Session {
    let mut s = Session::new();
    s.script(script).unwrap_or_else(|e| panic!("{e}"));
    s
}

#[test]
fn a_curved_curtain_walls_panels_are_flat_chords_of_its_segment_on_its_arc() {
    // A half circle 10 m across, on a 1500 mm grid: each panel a chord 1500 long, its ends on the arc.
    let s = session(
        r#"type {"category": "wall", "name": "CW", "curtain": {"columns": {"segments": [1500]}, "rows": {"segments": [3000]}}}
               wall {"points": [[-5000, 0], [5000, 0]], "arc": 180, "type": "CW", "height": 3000}"#,
    );
    let w = s.model.wall(100002).unwrap_or_else(|| panic!("no wall"));
    let l = openarchistudio_core::curtain::layout(&s.model, w);
    assert!(l.surface.faceted(), "{:?}", l.surface);
    let r = 5000.0;
    for k in &l.surface.knots {
        assert!((k.1.length() - r).abs() < 1e-6, "on the arc: {k:?}");
    }
    let whole: Vec<f64> = l.surface.knots.windows(2).map(|p| p[0].1.dist(p[1].1)).collect();
    // All but the last are the segment; the last takes what's left.
    assert!(whole[..whole.len() - 1].iter().all(|c| (c - 1500.0).abs() < 1e-3), "{whole:?}");
    assert!(*whole.last().unwrap_or(&0.0) <= 1500.0 + 1e-3);
    // Its run is those chords' length, a little less than the arc's.
    assert!((l.surface.length() - whole.iter().sum::<f64>()).abs() < 1e-3);
    assert!(l.surface.length() < PI * r);
    // A panel's centre is on its chord, at its offset from the grid plane: as far from the chord's line as those two.
    let panel = l
        .parts
        .iter()
        .find(|p| l.shapes[p.shape as usize].kind == openarchistudio_core::curtain::PartKind::Panel)
        .unwrap_or_else(|| panic!());
    let c = l.surface.at(panel.centre[0], panel.centre[1], panel.centre[2]);
    let ((_, a), (_, b)) = l.surface.chord(panel.centre[0]).unwrap_or_else(|| panic!("no chord"));
    let off = (P2(c[0], c[1]) - a).dot((b - a).unit().perp());
    assert!((off - (l.surface.plane + panel.centre[2])).abs() < 1e-6, "{off} {c:?}");
}

#[test]
fn a_slanted_curtain_walls_rows_run_up_its_slope() {
    let s = session(
        r#"type {"category": "wall", "name": "CW", "curtain": {"columns": {"segments": [1500]}, "rows": {"segments": [1000]}}}
               wall {"points": [[0, 0], [6000, 0]], "type": "CW", "height": 3000, "slant": 30}"#,
    );
    let w = s.model.wall(100002).unwrap_or_else(|| panic!("no wall"));
    let l = openarchistudio_core::curtain::layout(&s.model, w);
    let face = 3000.0 / 30f64.to_radians().cos();
    // 3464 mm up the slope: three whole rows and a cut one.
    assert_eq!(l.rows.len(), 4);
    assert!((l.rows.last().map_or(0.0, |r| r.to) - face).abs() < 1e-6);
    // Its top row's top is at the wall's top, leant toward its exterior (north).
    let (top, foot) = (l.surface.at(3000.0, face, 0.0), l.surface.at(3000.0, 0.0, 0.0));
    assert!((top[2] - 3000.0).abs() < 1e-6 && (top[1] - foot[1] - 3000.0 * 30f64.to_radians().tan()).abs() < 1e-6, "{top:?}");
    // A ray at the face meets it where it was aimed.
    let aim = l.surface.at(2000.0, 1500.0, 0.0);
    let hit = l.surface.hit([aim[0], aim[1] - 5000.0, aim[2]], aim).unwrap_or_else(|| panic!("a hit"));
    assert!((hit.0 - 2000.0).abs() < 1e-6 && (hit.1 - 1500.0).abs() < 1e-6, "{hit:?}");
}
