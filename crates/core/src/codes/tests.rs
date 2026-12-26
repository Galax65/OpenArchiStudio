use crate::engine::Session;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn stair_of(s: &Session, id: u64) -> crate::model::Stair {
    match s.model.elements.get(id) {
        Some(crate::model::Element::Stair(st)) => st.clone(),
        _ => panic!("{id} is no stair"),
    }
}

#[test]
fn a_stair_in_a_tower_measures_its_headroom_to_what_is_over_it_and_only_that() {
    let m = crate::sample::highrise(12).unwrap();
    let mut s = Session::new();
    s.reset(m, None);
    // Under the beam along y = 24000 and up through the next storey's floor and the ceiling under it.
    let id = run(&mut s, "stair", json!({"start": [20000, 20000], "end": [20000, 25000]}))["id"].as_u64().unwrap();
    let st = stair_of(&s, id);
    let m = &s.model;
    let over: Vec<_> = crate::stairs::headroom(m, &st, 2100.0);
    let kinds: std::collections::BTreeSet<&str> = over.iter().filter_map(|(id, ..)| m.elements.get(*id)).map(|e| e.category()).collect();
    assert!(["floor", "ceiling", "beam"].iter().all(|k| kinds.contains(k)), "{kinds:?}");
    // Nothing of a storey above the one it climbs, and nothing not over it in plan.
    let top = crate::stairs::treads(m, &st).iter().map(|(_, z)| *z).fold(f64::NEG_INFINITY, f64::max);
    for (id, ..) in &over {
        let under = match m.elements.get(*id) {
            Some(crate::model::Element::Floor(f)) => {
                m.elevation(f.level) + f.offset - m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness)
            }
            Some(crate::model::Element::Ceiling(c)) => m.elevation(c.level) + c.offset,
            Some(e @ crate::model::Element::Beam(_)) => m.run_geom(e).unwrap().z_span().0,
            _ => continue,
        };
        assert!(under < top + 2100.0, "{id} at {under}, over a stair whose top step is at {top}");
    }
    // The tower's whole height is not looked through: as quick at 12 storeys as the code check needs while drawing.
    let t = std::time::Instant::now();
    for _ in 0..10 {
        crate::codes::stair_findings(m, &st);
    }
    let each = t.elapsed() / 10;
    assert!(each < std::time::Duration::from_millis(200), "{each:?} for each code check");
}
