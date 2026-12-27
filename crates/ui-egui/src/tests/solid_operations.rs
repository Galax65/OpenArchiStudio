use super::*;
use openarchistudio_core::solid_operations::{Kind, Link, Surface, links};

const CROSS: &str = r#"wall {"points":[[0,0],[9000,0]]}
wall {"points":[[2000,-2000],[2000,2000]]}
wall {"points":[[6000,-2000],[6000,2000]]}"#;

fn pick(h: &mut Harness<BimApp>, ids: &[Id]) {
    h.state_mut().selection = ids.to_vec();
    h.run();
}

fn relations(h: &Harness<BimApp>) -> Vec<Link> {
    links(&h.state().session.model)
}

#[test]
fn solid_operations_palette_stores_both_sets_replaces_them_and_executes_one_undo_step() {
    let mut h = app(CROSS);
    let walls = ids(&h, "wall");
    pick(&mut h, &walls[..1]);
    assert!(h.state().context_items().iter().flatten().any(|i| i.action == Action::SolidOperations && i.enabled));
    h.state_mut().act(Action::SolidOperations);
    h.run();
    press(&mut h, "Get Target Elements");
    pick(&mut h, &walls[1..2]);
    press(&mut h, "Get Operator Elements");
    pick(&mut h, &walls[2..]);
    press(&mut h, "Get Operator Elements");
    pick(&mut h, &[]);
    press(&mut h, "Select stored targets");
    assert_eq!(h.state().selection, walls[..1]);
    press(&mut h, "Select stored operators");
    assert_eq!(h.state().selection, walls[2..]);
    press(&mut h, "Use own attributes");
    press(&mut h, "Execute");
    let expected = vec![Link { target: walls[0], operator: walls[2], operation: Kind::Subtract, surface: Surface::Target }];
    assert_eq!(relations(&h), expected);
    press(&mut h, "Hide operators");
    assert!(h.state().temporary().unwrap().operators.contains(&walls[2]));
    assert_eq!(links(&h.state_mut().view_model()), expected);
    assert_eq!(relations(&h), expected);
    press(&mut h, "Show operators");
    assert!(!h.state().temporary().is_some_and(|t| t.hides()));
    pick(&mut h, &walls[2..]);
    h.state_mut().exec("undo", &json!({})).unwrap();
    assert!(relations(&h).is_empty());
    h.state_mut().exec("redo", &json!({})).unwrap();
    assert_eq!(relations(&h), expected);
    h.run();
    press(&mut h, "Targets of selected elements");
    assert_eq!(h.state().selection, [walls[2], walls[0]]);
    press(&mut h, "Other selected elements");
    assert!(relations(&h).is_empty());
    press(&mut h, "Select stored targets");
    assert_eq!(h.state().selection, walls[..1]);
}

#[test]
fn solid_operations_maintenance_uses_only_the_current_selection_and_keeps_unrelated_pairs() {
    let mut h = app(CROSS);
    let w = ids(&h, "wall");
    let ctx = egui::Context::default();
    assert!(h.state_mut().execute_action(&ctx, "ui.solid_operations"));
    h.state_mut().exec("solid_operation", &json!({"action":"apply","targets":[w[0]],"operators":&w[1..],"operation":"subtract"})).unwrap();
    pick(&mut h, &w[1..]);
    assert!(h.query_by_label("Connections").is_none());
    pick(&mut h, &w[1..2]);
    press(&mut h, "All targets");
    assert_eq!(relations(&h), [Link { target: w[0], operator: w[2], operation: Kind::Subtract, surface: Surface::Operator }]);
    pick(&mut h, &w[..1]);
    press(&mut h, "Operators of selected elements");
    assert_eq!(h.state().selection, [w[0], w[2]]);
    pick(&mut h, &w[..1]);
    press(&mut h, "All operators");
    assert!(relations(&h).is_empty());
    h.state_mut().exec("undo", &json!({})).unwrap();
    h.state_mut().act(Action::RemoveConnections);
    assert!(relations(&h).is_empty());
}

#[test]
fn solid_operations_grip_removes_just_the_chosen_pair_and_undo_restores_it() {
    let mut h = app(CROSS);
    let w = ids(&h, "wall");
    h.state_mut().exec("solid_operation", &json!({"action":"apply","targets":[w[0]],"operators":&w[1..],"operation":"subtract"})).unwrap();
    pick(&mut h, &w[..1]);
    press(&mut h, "Connections");
    assert_eq!(h.query_all_by_label("Remove connection").count(), 2);
    h.query_all_by_label("Remove connection").next().unwrap().click();
    h.run();
    let kept = relations(&h);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].target, w[0]);
    assert!(w[1..].contains(&kept[0].operator));
    h.state_mut().exec("undo", &json!({})).unwrap();
    assert_eq!(relations(&h).len(), 2);
    pick(&mut h, &w[1..]);
    assert!(h.query_by_label("Connections").is_none());
}

#[test]
fn solid_operations_cross_story_selection_warns_and_reselects_in_3d() {
    let mut h = app(r#"wall {"points":[[0,0],[4000,0]],"level":"Level 1"}
wall {"points":[[1000,0],[6000,0]],"level":"Level 2"}"#);
    let w = ids(&h, "wall");
    h.state_mut().open_solid_operations();
    pick(&mut h, &w[..1]);
    press(&mut h, "Get Target Elements");
    assert!(h.state_mut().open_level_plan("Level 2"));
    pick(&mut h, &w[1..]);
    press(&mut h, "Get Operator Elements");
    press(&mut h, "Select stored targets");
    assert_eq!(h.state().selection, w[..1]);
    let first = h.state().session.model.levels()[0].0;
    assert_eq!(h.state().plan_level(), Some(first));
    h.state_mut().open_3d(None);
    pick(&mut h, &w);
    press(&mut h, "Get Target Elements");
    assert!(h.query_by_label("Targets are on different stories.").is_some());
    h.state_mut().open_sheet(Sheet::Plan(first));
    pick(&mut h, &[]);
    press(&mut h, "Select stored targets");
    assert_eq!(h.state().sheet, Sheet::View3D);
    assert_eq!(h.state().selection, w);
    assert!(relations(&h).is_empty());
}
