use openarchistudio_core::derived::Lookup;
use openarchistudio_core::engine::Session;
use openarchistudio_core::phasing;
use openarchistudio_core::testing::house::run;
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn phased_walls_keep_the_inserted_ids_and_serialized_undo_history() {
    let mut s = Session::new();
    run(&mut s, "phase", json!({"now": "New Construction"}));
    run(&mut s, "option", json!({"set": "Facade", "options": ["Brick", "Glass"]}));
    run(&mut s, "option", json!({"now": "Facade: Glass"}));
    let before = s.model.to_json().unwrap();
    let _ = s.model.lookup();
    let reply = run(&mut s, "wall", json!({"points": [[0, 0], [4000, 0], [4000, 3000]]}));
    let ids: BTreeSet<_> = reply["ids"].as_array().unwrap().iter().map(|id| id.as_u64().unwrap()).collect();
    assert_eq!(ids.len(), 2);
    for id in &ids {
        let params = s.model.elements.get(*id).unwrap().params().unwrap();
        assert_eq!(params[phasing::CREATED], "New Construction");
        assert_eq!(params[phasing::OPTION], "Facade: Glass");
    }
    let journal = s.model.elements.touched();
    assert_eq!(*s.model.lookup(), Lookup::of(&s.model.elements));
    let after = s.model.to_json().unwrap();
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.to_json().unwrap(), before);
    run(&mut s, "redo", json!({}));
    assert_eq!(s.model.to_json().unwrap(), after);
    assert_eq!(journal, Some(ids), "the next lookup needs the two new wall ids");
}

#[test]
fn a_stamped_opening_keeps_its_host_reference_in_the_incremental_lookup() {
    let mut s = Session::new();
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [6000, 0]]}))["ids"][0].as_u64().unwrap();
    run(&mut s, "phase", json!({"now": "Existing"}));
    let guid = s.model.guid(wall);
    assert_eq!(s.model.lookup().referrers(&guid).count(), 0);
    let door = run(&mut s, "door", json!({"wall": wall, "offset": 2000}))["id"].as_u64().unwrap();
    let params = s.model.elements.get(door).unwrap().params().unwrap();
    assert_eq!(params[phasing::CREATED], "Existing");
    let lookup = s.model.lookup();
    assert!(lookup.referrers(&guid).any(|id| id == door));
    assert_eq!(*lookup, Lookup::of(&s.model.elements));
    assert!(s.model.elements.touched().is_some_and(|ids| ids.contains(&door)), "the journal must name the opening");
}

#[test]
fn stamping_an_already_matching_wall_keeps_its_revision() {
    let mut s = Session::new();
    run(&mut s, "phase", json!({"now": "New Construction"}));
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [4000, 0]]}))["ids"][0].as_u64().unwrap();
    let revision = s.model.elements.revision(wall).unwrap();
    for copies in [false, true] {
        s.stamp(wall, copies);
        assert_eq!(s.model.elements.revision(wall), Some(revision), "unchanged stamp, copies={copies}");
    }
}
