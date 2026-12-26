use crate::engine::Session;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Every element's check costs what is near it, never what is in the building: a room or a door of a 20-storey tower is
/// checked in about the time one of a 4-storey tower is.
#[test]
fn a_room_or_a_door_is_checked_in_the_same_time_however_tall_the_building() {
    let mut each = Vec::new();
    for storeys in [4, 20] {
        let mut s = Session::new();
        *s.model_mut() = crate::sample::highrise(storeys).unwrap();
        run(&mut s, "building_code", json!({"set": "ibc"}));
        let levels: Vec<u64> = s.model.levels().iter().map(|(id, _)| *id).collect();
        let mut held = Vec::new();
        for level in levels.iter().take(storeys as usize) {
            held.push(run(&mut s, "room", json!({"point": [6000, 6000], "level": level, "name": "Bedroom"}))["id"].as_u64().unwrap());
            // A door where the façade's windows leave room for one.
            for x in [500, 1500, 2500, 3500, 4500, 5500] {
                if let Ok(d) = s.execute("door", &json!({"at": [x, 0], "level": level})) {
                    held.push(d["id"].as_u64().unwrap());
                    break;
                }
            }
        }
        // Warm: what the model keeps (the lookup, the rooms) is made once, as it is in the window.
        let m = (*s.model).clone();
        let check = |id: u64| m.elements.get(id).map_or(0, |e| crate::codes::findings(&m, id, e).len());
        held.iter().for_each(|id| {
            check(*id);
        });
        let t = std::time::Instant::now();
        let rounds = 5;
        for _ in 0..rounds {
            for id in held.iter().take(8) {
                check(*id);
            }
        }
        each.push(t.elapsed().as_secs_f64() / f64::from(rounds * 8));
    }
    // Generous, for a debug build on a busy machine: what matters is that it doesn't grow with the building.
    assert!(each[1] < each[0] * 3.0 + 0.002, "4 storeys {:.3} ms, 20 storeys {:.3} ms an element", each[0] * 1e3, each[1] * 1e3);
}
