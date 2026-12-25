//! The two Run Script actions: Manage > Macros > Run Script, and PyAddins, which keeps its own.

use super::*;
use crate::shortcuts::{ActionKind, Category, Config, Profile, Shortcuts, parse_binding, registry, resolve_action};

#[test]
fn the_two_run_script_actions_have_distinct_ids_and_labels() {
    let manage = registry().get("ui.manage.run_script").expect("Manage > Macros > Run Script is an action");
    assert_eq!(manage.label, "Run Script");
    assert_eq!(manage.category, Category::Manage);
    assert_eq!(manage.kind, ActionKind::Dialog);
    let pyaddin = registry().get("ui.pyaddins.run_script").expect("PyAddins' run is an action");
    assert_eq!(pyaddin.label, "Run PyAddin Script");
    assert_eq!(pyaddin.category, Category::Other);
    assert_eq!(pyaddin.kind, ActionKind::Immediate);
    assert_eq!(registry().by_label("Run Script").map(|a| a.id.to_string()), Some("ui.manage.run_script".to_string()));
    assert_eq!(registry().by_label("Run PyAddin Script").map(|a| a.id.to_string()), Some("ui.pyaddins.run_script".to_string()));
    assert_eq!(registry().actions().iter().filter(|a| a.label == "Run Script").count(), 1);
}

#[test]
fn execute_action_opens_macros_or_runs_pyaddins_by_id() {
    let mut h = app(BOX);
    let ctx = h.ctx.clone();
    h.state_mut().pyaddins.open = Some("Row".into());
    assert!(h.state_mut().execute_action(&ctx, "ui.manage.run_script"));
    assert!(h.state().run_script.is_some());
    assert!(!h.state().pyaddins.run_open, "the Macros action does not run a PyAddin");
    h.state_mut().run_script = None;
    assert!(h.state_mut().execute_action(&ctx, "ui.pyaddins.run_script"));
    assert!(h.state().pyaddins.run_open);
    assert!(h.state().run_script.is_none(), "the PyAddins action does not open Macros");
}

#[test]
fn execute_shortcut_action_runs_the_legacy_names_by_their_new_meaning() {
    let mut h = app(BOX);
    h.state_mut().pyaddins.open = Some("Row".into());
    h.state_mut().pyaddins.run_open = false;
    assert!(h.state_mut().execute_shortcut_action("Run Script"));
    assert!(h.state().run_script.is_some());
    assert!(!h.state().pyaddins.run_open);
    h.state_mut().run_script = None;
    assert!(h.state_mut().execute_shortcut_action("Run PyAddin Script"));
    assert!(h.state().pyaddins.run_open);
}

#[test]
fn run_script_opens_macros_and_never_runs_the_pyaddin_open_in_the_player() {
    let mut h = app(BOX);
    h.state_mut().pyaddins.open = Some("Row".into());
    h.state_mut().pyaddins.run_open = false;
    shortcut(&mut h, "RS");
    assert!(h.state().run_script.is_some(), "it opens Manage > Macros > Run Script");
    assert!(!h.state().pyaddins.run_open, "it does not ask PyAddins to run");
    assert!(h.state().pyaddins.running.is_none());
}

#[test]
fn macro_and_addin_shortcuts_have_distinct_ids() {
    let base = Config::defaults(Profile::Archicad);
    let version_two = json!({
        "version": 2,
        "profile": "custom",
        "overrides": [
            {"action": "ui.manage.run_script", "keys": ["Alt+F8"]},
            {"action": "ui.pyaddins.run_script", "keys": ["Alt+F9"]},
            {"action": "unknown.foo", "keys": ["Alt+F10"]}
        ]
    });
    let config = Config::from_json(&version_two, &base);
    assert!(config.bindings.iter().any(|(action, keys)| action == "ui.manage.run_script" && keys == &["Alt+F8"]));
    assert!(config.bindings.iter().any(|(action, keys)| action == "ui.pyaddins.run_script" && keys == &["Alt+F9"]));
    let set = Shortcuts::from_config(&config);
    let manage = resolve_action("ui.manage.run_script").unwrap();
    let pyaddin = resolve_action("ui.pyaddins.run_script").unwrap();
    assert!(set.bindings(&manage).contains(&parse_binding("Alt+F8").unwrap()));
    assert!(set.bindings(&pyaddin).contains(&parse_binding("Alt+F9").unwrap()));
}
