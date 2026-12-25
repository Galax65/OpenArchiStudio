//! The object dialogs through `App`, with no window: opened on the document shown, the keys that are theirs while one is open, what a press
//! does to the draft and never to the project, and the type Object Types picks being the one the views preview.

use rune::{Key, KeyEvent, Mods};
use serde_json::json;

use super::*;
use crate::object::dialogs::Kind;

const CABINET: &str = r#"{"name": "Cabinet", "category": "generic", "parameters": [{"name": "Width", "value": 1000}, {"name": "Depth", "value": 600}], "types": {"A": {}, "B": {"Width": 600}}, "forms": [{"profile": [[0, 0], ["Width", 0], ["Width", "Depth"], [0, "Depth"]], "to": 500}]}"#;

fn cabinet() -> App {
    let mut app = App::sample();
    let definition: Value = serde_json::from_str(CABINET).expect("JSON");
    let loaded = app.session.execute("object", &definition);
    assert!(loaded.is_ok(), "{loaded:?}");
    assert!(app.edit_object("Cabinet"), "{:?}", app.message);
    app
}

fn key(key: Key) -> KeyEvent {
    KeyEvent { key, mods: Mods::default() }
}

#[test]
fn the_dialogs_keys_are_its_own_and_escape_says_no() {
    let mut app = cabinet();
    assert!(!app.object_dialog_open());
    assert!(app.open_object_dialog(Kind::Types) && app.object_dialog_open());
    // The document's Delete and Ctrl+Z are not the dialog's: the box with the focus takes what it is typed.
    assert!(!app.object_key(&key(Key::Delete)), "a key goes on to the box that has the focus");
    assert!(!app.object_key(&key(Key::Command('z'))));
    assert!(app.object_dialog_open());
    assert!(app.object_key(&key(Key::Escape)), "Escape is taken");
    assert!(!app.object_dialog_open(), "and closes it");
    // With none open the document's keys are the document's again.
    assert!(app.object_key(&key(Key::Delete)), "Delete is the document's");
}

#[test]
fn escape_inside_a_page_goes_back_to_the_table_not_out_of_the_dialog() {
    let mut app = cabinet();
    app.open_object_dialog(Kind::Types);
    assert!(app.object_dialog_press("new_type", 0));
    assert!(app.object_key(&key(Key::Escape)));
    assert!(app.object_dialog_open(), "the Name page closed, the table is back");
    assert!(app.object_key(&key(Key::Escape)));
    assert!(!app.object_dialog_open());
}

#[test]
fn a_press_changes_the_draft_and_never_the_project() {
    let mut app = cabinet();
    let project = app.session.model.objects.get("Cabinet").cloned();
    let before = std::sync::Arc::clone(&app.session.model);
    app.open_object_dialog(Kind::Category);
    let i = (0..8).find(|i| app.object_dialog_edit(*i).text == "Cabinet").expect("the name box");
    app.object_dialog_edit(i).replace_text("Chest".to_string());
    assert!(!app.object_dialog_press("ok", 0), "{:?}", app.message);
    assert_eq!(app.objects.active_doc().map(|d| d.name()).as_deref(), Some("Chest"));
    assert!(std::sync::Arc::ptr_eq(&before, &app.session.model), "the project's model is the one it was");
    assert_eq!(app.session.model.objects.get("Cabinet").cloned(), project);
    assert!(app.object_undo(), "the dialog's step is the document's own");
    assert_eq!(app.objects.active_doc().map(|d| d.name()).as_deref(), Some("Cabinet"));
}

#[test]
fn the_type_object_types_picks_is_the_one_the_views_preview() {
    let mut app = cabinet();
    assert_eq!(app.objects.active_doc().map(|d| d.preview_type()).as_deref(), Some("A"));
    app.open_object_dialog(Kind::Types);
    app.object_dialog_choose(0, 1);
    assert_eq!(app.objects.active_doc().and_then(|d| d.views.type_name.clone()).as_deref(), Some("B"));
    assert_eq!(app.objects.active_doc().map(|d| d.preview_type()).as_deref(), Some("B"));
    // Opened again, it starts on the type previewed.
    app.object_dialog_press("cancel", 0);
    app.open_object_dialog(Kind::Types);
    let on = app.objects.active_doc().and_then(|d| d.dialogs.open.as_ref()).and_then(|o| o.dialog.choice(0)).and_then(|c| c.current);
    assert_eq!(on, Some(1));
}

#[test]
fn a_dialog_goes_with_its_document_and_a_stale_press_does_nothing() {
    let mut app = cabinet();
    let id = app.objects.active.expect("the document");
    app.open_object_dialog(Kind::Types);
    assert!(app.object_dialog_open());
    app.objects.remove(id);
    assert!(!app.object_dialog_open() && !app.object_dialog_press("ok", 0));
    app.object_dialog_choose(0, 0);
    assert_eq!(app.object_dialog_edit(0).text, "", "a stale handler's box is nobody's");
    // No document, no dialog to open.
    assert!(!app.open_object_dialog(Kind::Category));
}

#[test]
fn a_refused_command_leaves_the_dialog_open_with_the_cores_words_and_the_draft_as_it_was() {
    let mut app = cabinet();
    let was = app.objects.active_doc().and_then(|d| d.object_definition().cloned());
    app.open_object_dialog(Kind::Types);
    let host_refusal = {
        let id = app.objects.active.expect("the document");
        let mut host = DocHost { app: &mut app, doc: id };
        host.execute("object", &json!({"parameter": {"name": "  "}}))
    };
    assert!(host_refusal.is_err(), "a parameter with no name is refused");
    assert_eq!(app.objects.active_doc().and_then(|d| d.object_definition().cloned()), was);
    assert!(app.object_dialog_open(), "and the dialog is still there");
}

#[test]
fn manage_opens_the_projects_own_dialog_over_the_document_with_its_note_and_escape_closes_it() {
    use crate::object::dialogs::Manage;
    let mut app = cabinet();
    assert!(app.object_manage_note().is_none());
    app.open_object_manage(Manage::Materials);
    assert!(app.dialogs.library.is_some());
    let note = app.object_manage_note().expect("a note");
    assert!(note.contains("Materials") && note.contains("updates the project immediately"), "{note}");
    assert!(!app.object_key(&key(Key::Delete)), "the keys go on to the dialog's boxes");
    assert!(app.object_key(&key(Key::Escape)) && !app.dialogs.any() && app.object_manage_note().is_none());
    app.open_object_manage(Manage::ProjectUnits);
    assert!(app.dialogs.settings.is_some());
    assert!(app.object_manage_note().is_some_and(|n| n.contains("Project Units")));
    // Asking twice does not close it.
    app.open_object_manage(Manage::ProjectUnits);
    assert!(app.dialogs.settings.is_some());
    app.close_dialogs();
    app.open_object_manage(Manage::ObjectStyles);
    assert!(app.dialogs.library.as_ref().is_some_and(|d| d.info.title == "Object Styles"), "the project's pens");
}

#[test]
fn a_selection_a_dialog_made_is_the_documents_and_a_work_plane_set_is_kept() {
    let mut app = cabinet();
    let id = app.objects.active.expect("the document");
    let mut host = DocHost { app: &mut app, doc: id };
    let chosen = host.execute("select", &json!({"how": "replace", "items": [{"form": 0}, {"nonsense": 1}]}));
    assert!(chosen.is_ok());
    let plane = host.execute("work_plane", &json!({"plane": "not a plane"}));
    assert!(plane.is_err(), "a plane that is not one is refused");
    assert_eq!(app.objects.active_doc().map(|d| d.selection.len()), Some(1), "what decodes is selected, the rest is left out");
}

#[test]
fn escape_closes_a_list_that_is_open_before_it_closes_the_dialog() {
    let mut app = cabinet();
    app.open_object_dialog(Kind::Types);
    app.object_dialog_toggle(0);
    let list = |app: &App| app.objects.active_doc().and_then(|d| d.dialogs.open.as_ref()).and_then(|o| o.list);
    assert_eq!(list(&app), Some(0));
    assert!(app.object_key(&key(Key::Escape)) && app.object_dialog_open(), "the list closed, the dialog did not");
    assert_eq!(list(&app), None);
    assert!(app.object_key(&key(Key::Escape)) && !app.object_dialog_open());
}
