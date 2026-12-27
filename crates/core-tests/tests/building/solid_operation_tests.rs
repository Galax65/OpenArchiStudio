//! Ordered associations, old host cuts and the command path shared by the UI and agents.
use openarchistudio_core::cowork;
use openarchistudio_core::engine::Session;
use openarchistudio_core::model::{Id, Model};
use openarchistudio_core::solid_operations::{Kind, Link, Surface, assigned, links};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, command: &str, p: Value) -> Value {
    s.execute(command, &p).unwrap_or_else(|e| panic!("{command} {p}: {e}"))
}

fn refused(s: &mut Session, p: Value) {
    let before = Arc::clone(&s.model);
    assert!(s.execute("solid_operation", &p).is_err(), "{p}");
    assert_eq!(*s.model, *before, "partial change after {p}");
}

fn column(s: &mut Session, x: i32) -> Id {
    run(s, "column", json!({"at": [x, 500], "height": 2500}))["id"].as_u64().unwrap()
}

fn slab(s: &mut Session) -> Id {
    run(s, "floor", json!({"boundary":[[0,0],[4000,0],[4000,3000],[0,3000]], "offset":1200}))["id"].as_u64().unwrap()
}

fn cut(s: &mut Session, target: Id, operator: Id) {
    let result = run(s, "solid_operation", json!({"action":"apply","operation":"subtract","targets":[target],"operators":[operator]}));
    assert_eq!(result["count"], 1);
}

#[test]
fn ordered_links_accept_guids_survive_arch_and_follow_undo_and_redo() {
    let mut s = Session::new();
    let target = slab(&mut s);
    let a = column(&mut s, 500);
    let b = column(&mut s, 1500);
    let (t, g) = (s.model.guid(target), s.model.guid(a));
    let apply = json!({"action":"apply","targets":[t],"operators":[b,g,b],"operation":"subtract","surface":"target"});
    let made = run(&mut s, "solid_operation", apply.clone());
    let expected = [b, a].map(|operator| Link { target, operator, operation: Kind::Subtract, surface: Surface::Target });
    assert_eq!(made["links"], json!(expected));
    assert_eq!(assigned(&s.model, target), expected);
    let checked = Arc::clone(&s.model);
    assert_eq!(run(&mut s, "solid_operation", apply)["count"], 0);
    let found = run(&mut s, "solid_operation", json!({"action":"list","operators":[g]}));
    assert_eq!(found["links"], json!([expected[1]]));
    assert!(Arc::ptr_eq(&s.model, &checked));
    let archive = s.model.to_project_archive().unwrap();
    let text = openarchistudio_core::project_file::unpack(archive, 128 << 20).unwrap();
    let read = Model::from_json(&text).unwrap();
    assert_eq!(assigned(&read, target), expected);
    assert_eq!(read.solid_operations[&t][1].operator, g);
    run(&mut s, "undo", json!({}));
    assert!(links(&s.model).is_empty());
    run(&mut s, "redo", json!({}));
    assert_eq!(links(&s.model), expected);
    run(&mut s, "delete", json!({"ids":[a]}));
    assert_eq!(links(&s.model), [expected[0]]);
    run(&mut s, "delete", json!({"ids":[target]}));
    assert!(s.model.solid_operations.is_empty());
    assert!(s.model.elements.contains_key(b));
    run(&mut s, "undo", json!({}));
    assert_eq!(links(&s.model), [expected[0]]);
}

#[test]
fn reject_invalid_selections_and_cycles_without_changing_the_project() {
    let mut s = Session::new();
    let target = slab(&mut s);
    let a = column(&mut s, 500);
    let b = column(&mut s, 1500);
    cut(&mut s, target, a);
    for p in [
        json!({"action":"apply","targets":[a],"operators":[target],"operation":"union"}),
        json!({"action":"apply","targets":[b,a],"operators":[a],"operation":"subtract"}),
        json!({"action":"apply","targets":[target],"operators":[b],"operation":"difference"}),
        json!({"action":"apply","targets":[target],"operators":[b],"operation":"subtract","surface":"unknown"}),
        json!({"action":"apply","targets":[target],"operators":[b,100000],"operation":"subtract"}),
        json!({"action":"apply","targets":[target],"operators":[b,999999],"operation":"subtract"}),
        json!({"action":"remove","operators":[]}),
        json!({"action":"remove"}),
        json!({"action":"remove","ids":[target],"targets":[target]}),
        json!({"action":"remove","operaters":[b]}),
    ] {
        refused(&mut s, p);
    }
    assert_eq!(assigned(&s.model, target)[0].surface, Surface::Operator);
    let mut missing = (*s.model).clone();
    let t = missing.guid(target);
    missing.solid_operations.get_mut(&t).unwrap()[0].operator = missing.elements.fresh();
    assert!(missing.check().is_err());
    let mut doubled = (*s.model).clone();
    let ops = doubled.solid_operations.get_mut(&t).unwrap();
    ops.push(ops[0]);
    assert!(doubled.check().is_err());
}

#[test]
fn native_cuts_join_the_graph_and_removal_filters_both_ends() {
    let mut s = Session::new();
    let target = slab(&mut s);
    let a = column(&mut s, 500);
    let b = column(&mut s, 1500);
    run(&mut s, "modify", json!({"id":target, "solid_cuts":[a]}));
    run(&mut s, "object", json!({"name":"Punch","types":{"A":{}},"forms":[{"profile":[[-80,-80],[80,-80],[80,80],[-80,80]],"to":300}]}));
    let punch = run(&mut s, "component", json!({"object":"Punch","variant":"A","at":[2500,1500]}))["id"].as_u64().unwrap();
    run(&mut s, "modify", json!({"id":target,"upward_cuts":[punch]}));
    assert_eq!(links(&s.model).len(), 2);
    assert!(assigned(&s.model, target).is_empty());
    refused(&mut s, json!({"action":"apply","targets":[a],"operators":[target],"operation":"subtract"}));
    refused(&mut s, json!({"action":"apply","targets":[punch],"operators":[target],"operation":"union"}));
    cut(&mut s, target, b);
    let removed = run(&mut s, "solid_operation", json!({"action":"remove","targets":[target],"operators":[a,b],"operation":"subtract_up"}));
    assert_eq!(removed["count"], 0);
    run(&mut s, "solid_operation", json!({"action":"remove","targets":[target],"operators":[a]}));
    assert_eq!(links(&s.model).len(), 2);
    run(&mut s, "solid_operation", json!({"action":"remove","ids":[punch,b]}));
    assert!(links(&s.model).is_empty());
    run(&mut s, "undo", json!({}));
    assert_eq!(links(&s.model).len(), 2);
}

#[test]
fn copying_and_pasting_both_ends_rebinds_the_operator() {
    let mut s = Session::new();
    let target = slab(&mut s);
    let a = column(&mut s, 500);
    cut(&mut s, target, a);
    run(&mut s, "copy", json!({"ids":[target,a],"by":[5000,0]}));
    run(&mut s, "copy_to_clipboard", json!({"ids":[target,a],"view":100000}));
    run(&mut s, "paste", json!({"by":[0,5000],"view":100000}));
    let all = links(&s.model);
    assert_eq!(all.len(), 3);
    for edge in &all {
        assert_eq!(edge.operator == a, edge.target == target);
        assert_eq!(all.iter().filter(|x| x.operator == edge.operator).count(), 1);
    }
    run(&mut s, "delete", json!({"ids":[target,a]}));
    assert_eq!(links(&s.model).len(), 2);
    assert!(s.model.check().is_ok());
}

#[test]
fn cowork_tracks_creation_removal_and_branching_without_mutating_previous_models() {
    let mut s = Session::new();
    let target = slab(&mut s);
    let a = column(&mut s, 500);
    let b = column(&mut s, 1500);
    let original = Arc::clone(&s.model);
    cut(&mut s, target, a);
    let first = Arc::clone(&s.model);
    let remote = cowork::apply(&original, &cowork::delta(&original, &first).unwrap()).unwrap();
    assert_eq!(links(&remote), links(&first));
    run(&mut s, "undo", json!({}));
    cut(&mut s, target, b);
    let second = Arc::clone(&s.model);
    let remote = cowork::apply(&remote, &cowork::delta(&first, &second).unwrap()).unwrap();
    assert_eq!(links(&remote), links(&second));
    assert_eq!(links(&first)[0].operator, a);
    assert_eq!(links(&second)[0].operator, b);
    run(&mut s, "solid_operation", json!({"action":"remove","operators":[b]}));
    let remote = cowork::apply(&remote, &cowork::delta(&second, &s.model).unwrap()).unwrap();
    assert!(links(&remote).is_empty());
    assert!(links(&original).is_empty());
}
