use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Element;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn ramp(s: &Session, id: &Value) -> openarchistudio_core::model::Ramp {
    match s.model.elements.get(id.as_u64().unwrap()) {
        Some(Element::Ramp(r)) => r.clone(),
        _ => panic!("a ramp"),
    }
}

#[test]
fn a_ramp_drawn_along_a_line_climbs_each_flight_at_its_own_slope_and_a_landing_takes_the_corner() {
    let mut s = Session::new();
    // East 6 m at 5%, a landing turning north 1.2 m, north 4 m at 10%.
    let id = run(
        &mut s,
        "ramp",
        json!({"start": [0, 0], "width": 1200, "slope": 5, "path": [
                {"to": [6000, 0]}, {"to": [6000, 1200], "landing": true}, {"to": [6000, 5200], "slope": 10}]}),
    )["id"]
        .clone();
    let r = ramp(&s, &id);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &r);
    assert_eq!(ps.len(), 3);
    // The first flight ends square at the landing's inside corner, 5.4 m along: 270 up; the second 4 m, 400 up.
    assert!((ps[0].z.1 - 270.0).abs() < 1e-6, "{:?}", ps[0].z);
    assert!((ps[2].z.1 - 670.0).abs() < 1e-6, "{:?}", ps[2].z);
    assert!((r.height - 670.0).abs() < 1e-6, "it climbs as high as its flights: {}", r.height);
    // The landing covers the corner: from x 5400 (the flight ends square at the inside corner) to 6600, y -600 to 1200.
    let a = openarchistudio_core::geom::area(&ps[1].ring);
    assert!((a - 1200.0 * 1800.0).abs() < 1.0, "landing area {a}");
    // A slope typed for the first flight: twice as steep, half as long (2.7 m, and the corner's 0.6), the rest moved back.
    let steeper = openarchistudio_core::ramps::with_slope(&r, 0, 10.0);
    assert!((steeper.path[0].to.0 - 3300.0).abs() < 1e-6 && (steeper.path[2].to.0 - 3300.0).abs() < 1e-6, "{:?}", steeper.path);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &steeper);
    assert!((ps[0].z.1 - 270.0).abs() < 1e-6 && (ps[0].slope() - 10.0).abs() < 1e-6);
}

#[test]
fn a_ramp_drawn_along_its_left_edge_and_a_layered_type() {
    let mut s = Session::new();
    let id =
        run(&mut s, "ramp", json!({"start": [0, 0], "width": 1000, "slope": 5, "line": "left", "path": [{"to": [5000, 0]}]}))["id"].clone();
    let r = ramp(&s, &id);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &r);
    assert!(ps[0].left.iter().all(|p| p.1.abs() < 1e-6) && ps[0].right.iter().all(|p| (p.1 + 1000.0).abs() < 1e-6));
    assert_eq!(r.type_name, openarchistudio_core::model::RAMP_TYPE, "a new ramp has the starter type, 200 thick");
    let all = openarchistudio_core::ramps::with_all_slopes(&r, 10.0);
    assert!((all.path[0].to.0 - 2500.0).abs() < 1e-6 && all.slope == 10.0);
    assert!(
        (openarchistudio_core::ramps::degrees(100.0) - 45.0).abs() < 1e-9 && (openarchistudio_core::ramps::grade(8.0) - 12.5).abs() < 1e-9
    );
}

#[test]
fn a_circular_ramp_and_a_flipped_one() {
    let mut s = Session::new();
    // Round a centre at the origin, radius 3 m: two half turns.
    let id = run(
        &mut s,
        "ramp",
        json!({"start": [3000, 0], "slope": 5, "path": [{"to": [-3000, 0], "arc": 180}, {"to": [3000, 0], "arc": 180}]}),
    )["id"]
        .clone();
    let r = ramp(&s, &id);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &r);
    let length = 2.0 * std::f64::consts::PI * 3000.0;
    assert!((ps.iter().map(openarchistudio_core::ramps::Piece::length).sum::<f64>() - length).abs() < length * 0.01);
    assert!(ps[0].left.iter().all(|p| (p.length() - 2400.0).abs() < 1.0), "its inside edge, 600 in");
    run(&mut s, "flip", json!({"ids": [id]}));
    let r = ramp(&s, &id);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &r);
    assert!(ps[0].z.0 > ps[1].z.1, "flipped, it falls the way it was drawn");
}

#[test]
fn a_ramp_sketched_with_two_landings_round_a_corner() {
    let mut s = Session::new();
    // The sketch of an L: east along y 0..1000 from x 0 to 6000, then north along x 5000..6000 up to y 4000.
    let line = |a: [f64; 2], b: [f64; 2]| json!({"start": a, "end": b});
    let id = run(
        &mut s,
        "ramp",
        json!({"height": 300, "sketch": [
                line([0.0, 0.0], [6000.0, 0.0]), line([6000.0, 0.0], [6000.0, 4000.0]),
                line([0.0, 1000.0], [5000.0, 1000.0]), line([5000.0, 1000.0], [5000.0, 4000.0])],
                "runs": [[[0, 0], [0, 1000]], [[5000, 4000], [6000, 4000]],
                         [[2500, 0], [2500, 1000]], [[3500, 0], [3500, 1000]],
                         [[5000, 1500], [6000, 1500]], [[5000, 2500], [6000, 2500]]]}),
    )["id"]
        .clone();
    let r = ramp(&s, &id);
    let ps = openarchistudio_core::ramps::pieces(&s.model, &r);
    assert_eq!(ps.iter().map(|p| p.landing).collect::<Vec<_>>(), [false, true, false, true, false]);
    assert!((ps[4].z.1 - 300.0).abs() < 1e-6);
    assert!((ps[1].z.0 - ps[1].z.1).abs() < 1e-9, "a landing is flat");
    // The corner flight turns: its outline holds the corner square.
    assert!(openarchistudio_core::geom::contains(&ps[2].ring, P2(5500.0, 500.0)));
    // A railing down each side follows it round.
    let rl = run(&mut s, "railing", json!({"host": id, "side": "left"}))["ids"][0].as_u64().unwrap();
    let Some(Element::Railing(rl)) = s.model.elements.get(rl) else { panic!() };
    let line = openarchistudio_core::stairs::railing(&s.model, rl);
    assert!(line.len() >= 3, "{line:?}");
}
