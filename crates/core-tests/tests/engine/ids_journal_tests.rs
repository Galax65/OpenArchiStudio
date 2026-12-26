use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::*;
use openarchistudio_core::model::Model;
use serde_json::json;
use std::sync::Arc;

/// What the command `cmd` changed, as the model it left says.
fn changed(s: &mut Session, cmd: &str, p: serde_json::Value) -> Changed {
    let before = Arc::clone(&s.model);
    s.execute(cmd, &p).unwrap();
    s.model.changed_since(&before)
}

fn ids(v: &[Id]) -> Changed {
    Changed::Ids(v.iter().copied().collect())
}

#[test]
fn a_command_leaves_a_journal_of_the_elements_it_added_changed_and_removed() {
    let mut s = Session::new();
    let made = s.execute("wall", &json!({"points": [[0, 0], [5000, 0], [5000, 4000]]})).unwrap();
    let [a, b] = [0, 1].map(|i| made["ids"][i].as_u64().unwrap());
    let before = Arc::clone(&s.model);
    let door = s.execute("door", &json!({"at": [2500, 0]})).unwrap()["id"].as_u64().unwrap();
    assert_eq!(s.model.changed_since(&before), ids(&[door]));
    // Moving a wall stretches the one joined to it, and carries its door.
    let moved = changed(&mut s, "move", json!({"ids": [b], "by": [1000, 0]}));
    let Changed::Ids(moved) = moved else { panic!("{moved:?}") };
    assert!(moved.contains(&a) && moved.contains(&b), "{moved:?}");
    assert_eq!(changed(&mut s, "delete", json!({"ids": [door]})), ids(&[door]));
    // Undo and redo go to a model of the history, which shares the rest still: what differs.
    assert_eq!(changed(&mut s, "undo", json!({})), ids(&[door]));
    assert_eq!(changed(&mut s, "redo", json!({})), ids(&[door]));
    // A command that changes a setting changes everything there is to check, and so does undoing it.
    assert_eq!(changed(&mut s, "room_area", json!({"at": "finish"})), Changed::All);
    assert_eq!(changed(&mut s, "undo", json!({})), Changed::All);
    // Another model's elements: everything.
    assert_eq!(Model::new("x").changed_since(&s.model), Changed::All);
}
