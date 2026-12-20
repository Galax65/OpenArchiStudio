//! The Object Editor's handlers with no window: opening an object three ways, Save and Favorites, Load into Project with its question,
//! closing and its question, the document's own keys.

use std::path::PathBuf;

use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::object::Category;
use rune::{Key, KeyEvent, Mods};
use serde_json::json;

use super::*;
use crate::context::Action;
use crate::object::exists::{Choice, Overwrite};
use crate::object::select::{How, Picked};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rune-object-app-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

/// The sample house, with the Favorites in a folder of the test's own.
fn app(name: &str) -> App {
    let mut app = App::sample();
    app.objects.favorites = Some(folder(name).join("favorites.json"));
    app
}

/// The project with an object `Object 1` loaded, and a component of it placed and selected.
fn with_object(name: &str) -> (App, Id) {
    let mut app = app(name);
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("the document shown");
    assert!(app.load_object(id, true), "{:?}", app.message);
    assert!(app.objects.is_empty() && app.session.model.objects.contains_key("Object 1"));
    let placed = app.session.execute("component", &json!({"object": "Object 1", "variant": "1000 x 600", "at": [0, 0]}));
    assert!(placed.is_ok(), "{placed:?}");
    let component = app
        .session
        .model
        .elements
        .iter()
        .find(|(_, e)| e.object_ref().is_some_and(|(f, _)| f == "Object 1"))
        .map(|(id, _)| *id)
        .expect("the component");
    app.select(vec![component]);
    (app, component)
}

fn key(key: Key, cmd: bool, shift: bool) -> KeyEvent {
    KeyEvent { key, mods: Mods { cmd, shift, ..Mods::default() } }
}

fn types(app: &App) -> Option<usize> {
    app.session.model.objects.get("Object 1").map(|f| f.types.len())
}

#[test]
fn edit_object_opens_the_object_of_what_is_selected_and_an_open_one_comes_forward() {
    let (mut app, component) = with_object("edit");
    let offered: Vec<Action> = app.menu_items().iter().flatten().map(|i| i.action).collect();
    assert!(offered.contains(&Action::EditObject), "a component of an object offers it: {offered:?}");
    app.act(Action::EditObject);
    let doc = app.objects.active_doc().expect("the document is shown");
    assert_eq!((doc.name().as_str(), doc.original.as_deref(), doc.unsaved()), ("Object 1", Some("Object 1"), false));
    app.show_project();
    assert!(app.objects.active.is_none());
    app.select(vec![component]);
    app.act(Action::EditObject);
    assert_eq!(app.objects.docs().len(), 1, "one document for one object");
    assert!(app.objects.active.is_some());
    // What is not an object's does not offer it.
    let wall = app.session.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id).expect("a wall");
    app.show_project();
    app.select(vec![wall]);
    assert!(!app.menu_items().iter().flatten().any(|i| i.action == Action::EditObject));
    assert!(!app.edit_selected_object(), "and asking anyway opens nothing");
    assert_eq!(app.objects.docs().len(), 1);
}

#[test]
fn new_object_opens_a_blank_one_and_the_next_takes_the_next_name() {
    let mut app = app("new");
    assert!(app.new_object(Category::Door) && app.new_object(Category::Furniture));
    let names: Vec<String> = app.objects.docs().iter().map(|d| d.name()).collect();
    assert_eq!(names, ["Object 1", "Object 2"]);
    assert!(app.message.is_none() && app.objects.active_doc().is_some_and(|d| d.name() == "Object 2"));
    // The Start dialog closes when a document opens from it.
    app.open_start();
    assert!(app.dialogs.start.is_some());
    app.start_categories(true);
    assert!(app.dialogs.start.as_ref().is_some_and(|d| d.categories));
    assert!(app.start_new_object(Category::Window));
    assert!(app.dialogs.start.is_none() && app.objects.docs().len() == 3);
}

#[test]
fn open_object_brings_an_open_file_forward_and_says_why_a_file_is_not_an_object() {
    let dir = folder("open");
    let mut app = app("open");
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    let path = dir.join("Table.oas");
    assert!(app.save_object_to(id, path.clone()), "{:?}", app.message);
    app.show_project();
    assert!(app.open_object_file(&path));
    assert_eq!((app.objects.docs().len(), app.objects.active), (1, Some(id)), "the file is open already");
    // Another file: opened as a document of its own, the project untouched.
    let before = app.session.model.objects.len();
    let other = dir.join("Other.oas");
    std::fs::copy(&path, &other).expect("a copy");
    assert!(app.open_object_file(&other) && app.objects.docs().len() == 2);
    assert_eq!(app.session.model.objects.len(), before);
    // What is not an object says so in the status bar and opens nothing.
    let junk = dir.join("junk.oas");
    std::fs::write(&junk, "not an object").expect("a file");
    assert!(!app.open_object_file(&junk) && app.message.is_some() && app.objects.docs().len() == 2);
    app.message = None;
    assert!(!app.open_object_file(&dir.join("missing.oas")) && app.message.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_object_the_project_has_not_goes_straight_in_and_load_and_close_closes() {
    let mut app = app("load");
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    assert!(app.load_object(id, false), "{:?}", app.message);
    assert!(app.objects.asking.is_none() && app.session.model.objects.contains_key("Object 1"));
    assert!(!app.objects.get(id).expect("still open").unsaved(), "loaded counts as saved");
    // The project's own object, opened again and loaded unchanged: nothing is asked and nothing changes.
    assert!(app.edit_object("Object 1"));
    let again = app.objects.active.expect("a document");
    assert!(app.load_object(again, true));
    assert!(app.objects.asking.is_none() && app.objects.docs().len() == 1, "only the document that was not closed is left");
    assert!(app.objects.get(again).is_none());
}

#[test]
fn a_load_over_an_object_defined_otherwise_asks_and_the_answer_decides() {
    let (mut app, _) = with_object("exists");
    assert!(app.edit_object("Object 1"));
    let id = app.objects.active.expect("a document");
    app.objects.get_mut(id).expect("open").edit(json!({"types": {"1200 x 600": {"Width": 1200.0}}})).expect("a type added");
    assert!(app.objects.get(id).expect("open").unsaved());
    assert!(app.load_object(id, false));
    assert_eq!(app.objects.asking.as_ref().map(|a| a.name.as_str()), Some("Object 1"));
    assert_eq!(types(&app), Some(1), "nothing went in before the answer");
    // Cancel keeps the project's object as it is, and the document open and changed.
    assert!(!app.answer_exists(None));
    assert!(app.objects.asking.is_none() && types(&app) == Some(1) && app.objects.get(id).expect("open").unsaved());
    // Overwrite takes the draft's.
    assert!(app.load_object(id, true));
    assert!(app.answer_exists(Some(Overwrite::Version)), "{:?}", app.message);
    assert_eq!(types(&app), Some(2));
    assert!(app.objects.is_empty(), "Load into Project and Close closed it once it went in");
}

#[test]
fn an_answer_that_comes_after_the_document_closed_loads_nothing() {
    let (mut app, _) = with_object("gone");
    assert!(app.edit_object("Object 1"));
    let id = app.objects.active.expect("a document");
    app.objects.get_mut(id).expect("open").edit(json!({"types": {"1200 x 600": {"Width": 1200.0}}})).expect("a type added");
    assert!(app.load_object(id, false));
    app.objects.asking = app.objects.asking.take().map(|a| crate::object::exists::Asking { doc: crate::object::DocId(99), ..a });
    assert!(!app.answer_exists(Some(Overwrite::Version)));
    assert!(app.message.is_some() && types(&app) == Some(1));
}

#[test]
fn closing_a_changed_document_asks_and_each_answer_does_its_own() {
    let mut app = app("close");
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    assert!(app.close_object(id) && app.objects.is_empty(), "nothing changed, nothing asked");
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    app.objects.get_mut(id).expect("open").edit(json!({"rename": "Studio Test Stool"})).expect("a rename");
    assert!(app.close_object(id));
    assert_eq!((app.objects.closing, app.objects.docs().len()), (Some(id), 1), "it asks, and the document stays");
    assert!(app.answer_close(Choice::Cancel) && app.objects.closing.is_none() && app.objects.docs().len() == 1);
    assert!(app.close_object(id) && app.answer_close(Choice::Discard));
    assert!(app.objects.is_empty() && !app.session.model.objects.contains_key("Studio Test Stool"));
    // Load into Project and Close puts it in the project and closes it.
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    app.objects.get_mut(id).expect("open").edit(json!({"rename": "Studio Test Stool"})).expect("a rename");
    assert!(app.close_object(id) && app.answer_close(Choice::Load));
    assert!(app.objects.is_empty() && app.session.model.objects.contains_key("Studio Test Stool"), "{:?}", app.message);
    assert!(!app.close_object(id), "a document that is gone cannot be closed");
}

#[test]
fn save_goes_to_the_documents_file_and_favorites_to_the_favorites_file() {
    let dir = folder("save");
    let mut app = app("save");
    assert!(app.new_object(Category::Furniture));
    let id = app.objects.active.expect("a document");
    assert!(!app.object_has_file(id) && !app.save_object(id), "no file yet: Save asks where");
    let path = dir.join("Table.oas");
    assert!(app.save_object_to(id, path.clone()) && app.object_has_file(id), "{:?}", app.message);
    app.objects.get_mut(id).expect("open").edit(json!({"rename": "Table"})).expect("a rename");
    assert!(app.objects.get(id).expect("open").unsaved());
    assert!(app.save_object(id) && !app.objects.get(id).expect("open").unsaved());
    assert!(app.add_object_to_favorites(id), "{:?}", app.message);
    assert!(app.objects.favorites.as_ref().is_some_and(|f| f.is_file()));
    assert!(!app.save_object_to(crate::object::DocId(99), dir.join("x.oas")), "a document that is not open is not saved");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_documents_keys_are_its_own_and_the_projects_history_is_not_touched() {
    let mut app = app("keys");
    assert!(app.new_object(Category::Door));
    let id = app.objects.active.expect("a document");
    let project_before = std::sync::Arc::clone(&app.session.model);
    app.objects.get_mut(id).expect("open").edit(json!({"rename": "Gate"})).expect("a rename");
    assert!(app.object_key(&key(Key::Command('z'), true, false)));
    assert_eq!(app.objects.get(id).map(|d| d.name()).as_deref(), Some("Object 1"));
    assert!(app.object_key(&key(Key::Command('z'), true, true)));
    assert_eq!(app.objects.get(id).map(|d| d.name()).as_deref(), Some("Gate"));
    app.object_undo();
    assert!(app.object_key(&key(Key::Command('y'), true, false)));
    assert_eq!(app.objects.get(id).map(|d| d.name()).as_deref(), Some("Gate"));
    assert!(std::sync::Arc::ptr_eq(&project_before, &app.session.model), "the project was not touched");
    // Delete takes the selected form, Escape lets go of a selection and then falls through.
    app.objects.get_mut(id).expect("open").selection.apply(&[Picked::Form(0)], How::Replace);
    assert!(app.object_key(&key(Key::Delete, false, false)));
    assert_eq!(app.objects.get(id).and_then(|d| d.object_definition()).map(|f| f.forms.len()), Some(2));
    app.objects.get_mut(id).expect("open").selection.apply(&[Picked::Form(1)], How::Replace);
    assert!(app.object_key(&key(Key::Escape, false, false)) && app.objects.get(id).is_some_and(|d| d.selection.is_empty()));
    assert!(!app.object_key(&key(Key::Escape, false, false)), "nothing selected: Escape is not taken");
    assert!(!app.object_key(&key(Key::Text("-".into()), false, false)), "a key that is no shortcut's is not taken");
    // A letter that begins a shortcut waits for the next, and Escape drops it before it lets go of anything.
    assert!(app.object_key(&key(Key::Text("x".into()), false, false)) && app.object_key(&key(Key::Escape, false, false)));
    assert!(!app.object_key(&key(Key::Escape, false, false)));
}

#[test]
fn with_a_question_open_the_keys_are_its_and_escape_says_no() {
    let (mut app, _) = with_object("question");
    assert!(app.edit_object("Object 1"));
    let id = app.objects.active.expect("a document");
    app.objects.get_mut(id).expect("open").edit(json!({"types": {"1200 x 600": {"Width": 1200.0}}})).expect("a type added");
    assert!(app.load_object(id, false) && app.objects.asking.is_some());
    assert!(app.object_key(&key(Key::Command('z'), true, false)), "the key is swallowed");
    assert!(app.objects.get(id).is_some_and(|d| d.unsaved()), "and does nothing to the document");
    assert!(app.object_key(&key(Key::Escape, false, false)) && app.objects.asking.is_none());
    assert!(app.close_object(id) && app.objects.closing.is_some());
    assert!(app.object_key(&key(Key::Escape, false, false)) && app.objects.closing.is_none() && app.objects.docs().len() == 1);
}
