//! Object creation, opening and selection in the desktop workspace.
use super::*;

/// The system's file dialog the last press began, answered with `path`.
fn answer(h: &mut Harness<BimApp>, path: &std::path::Path) {
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("a dialog was begun");
    tx.send(Some(vec![path.to_path_buf()])).unwrap();
    h.run();
}

/// An object file, as Save Object writes one: Stool, a furniture object of one box, made in a session of its own.
fn stool(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("Reading Stool.oas");
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({"name": "Reading Stool", "category": "furniture", "types": {"Low": {}},
                "forms": [{"profile": [[0, 0], [400, 0], [400, 400], [0, 400]], "to": 450}]}),
    )
    .unwrap();
    s.execute("object", &json!({"name": "Reading Stool", "save": path.to_string_lossy()})).unwrap();
    path
}

/// The object document's name, as its title has it.
fn open_object(h: &Harness<BimApp>) -> Option<String> {
    h.state().active_object().map(|ed| ed.title().to_string())
}

/// The app on its start page, as the window opens with no project.
fn home() -> Harness<'static, BimApp> {
    let mut h = app("");
    h.state_mut().show_start_page();
    h.run();
    h
}

#[test]
fn the_start_pages_new_object_picks_a_category_and_closing_it_goes_back_to_the_page() {
    let mut h = home();
    // Headings, in capitals as the page sets them.
    h.get_by_label("MODELS");
    assert!(h.query_by_label("OBJECTS").is_none());
    let before = h.state().session.model.to_json().unwrap();
    assert!(h.query_by_label("New Object").is_none());
    let binding = crate::shortcuts::parse_binding("Ctrl+Alt+Shift+N").unwrap();
    h.state_mut().shortcuts.add_binding("ui.file.new_object", binding, true).unwrap();
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT, Key::N);
    h.run();
    press(&mut h, "Casework");
    press_near(&mut h, "OK", "Category:");
    assert!(!h.state().home.shown, "the object document has the window");
    assert_eq!(h.state().active_object().unwrap().draft_object().unwrap().category, openarchistudio_core::object::Category::Casework);
    press(&mut h, "Close Object");
    assert!(h.state().active_object().is_none());
    assert!(h.state().home.shown, "with no project behind it, the start page comes back");
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn the_start_pages_open_object_opens_an_object_file_and_a_project_behind_the_page_stays() {
    let dir = tempfile::tempdir().unwrap();
    let file = stool(dir.path());
    let mut h = app(BOX);
    let before = h.state().session.model.to_json().unwrap();
    // The page brought up over a project.
    press(&mut h, "Home");
    assert!(h.state().home.shown && h.state().home.over);
    assert!(h.query_by_label("Open Object…").is_none());
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::O);
    h.run();
    answer(&mut h, &file);
    assert_eq!(open_object(&h).as_deref(), Some("Reading Stool"));
    assert!(!h.state().home.shown);
    assert_eq!(h.state().active_object().unwrap().draft_object().unwrap().forms.len(), 1);
    press(&mut h, "Close Object");
    assert!(!h.state().home.shown, "the project behind the page is on screen again");
    assert_eq!(h.state().session.model.to_json().unwrap(), before);
}

#[test]
fn file_new_object_asks_for_a_category_over_the_project() {
    let mut h = app(BOX);
    file_menu(&mut h, "New", "Object…");
    assert!(h.state().new_object_dialog.is_some(), "New Object asks for its category");
    // Cancel opens nothing.
    press_near(&mut h, "Cancel", "Category:");
    assert!(h.state().new_object_dialog.is_none() && h.state().active_object().is_none());
    new_object_of(&mut h, "Lighting");
    let ed = h.state().active_object().expect("the object document is open");
    assert_eq!(ed.draft_object().unwrap().category, openarchistudio_core::object::Category::Lighting);
    press(&mut h, "Close Object");
    assert!(!h.state().home.shown, "the project is still open");
    assert_eq!(walls(&h).len(), 4);
}

#[test]
fn file_open_object_opens_an_object_file_that_load_into_project_loads() {
    let dir = tempfile::tempdir().unwrap();
    let file = stool(dir.path());
    let mut h = app(BOX);
    // Wide enough for the object document's Object Editor panel to show its tools rather than fold them.
    h.set_size(vec2(1600.0, 800.0));
    assert!(!h.state().session.model.objects.contains_key("Reading Stool"));
    file_menu(&mut h, "Open", "Object… Ctrl+Shift+O");
    answer(&mut h, &file);
    assert_eq!(open_object(&h).as_deref(), Some("Reading Stool"));
    assert!(!h.state().session.model.objects.contains_key("Reading Stool"), "opened, not loaded");
    press(&mut h, "Load into Project and Close");
    assert!(h.state().active_object().is_none(), "{}", h.state().status.text);
    assert_eq!(h.state().session.model.objects["Reading Stool"].types.keys().collect::<Vec<_>>(), ["Low"]);
}

#[test]
fn a_file_that_isnt_an_object_opens_nothing_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.json");
    std::fs::write(&file, "[1, 2, 3]").unwrap();
    let mut h = app(BOX);
    file_menu(&mut h, "Open", "Object… Ctrl+Shift+O");
    answer(&mut h, &file);
    assert!(h.state().active_object().is_none());
    assert!(h.state().status.error && h.state().status.text.contains("expected an .oas object"), "{}", h.state().status.text);
}

#[test]
fn new_object_is_in_file_and_not_on_the_start_page() {
    let mut h = app(BOX);
    press(&mut h, "File");
    press(&mut h, "New ⏵");
    assert!(h.query_by_label("Object…").is_some());
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    press(&mut h, "Home");
    assert!(h.query_by_label("New Object").is_none());
}

#[test]
fn edit_object_is_available_for_an_object_selection_and_placement_has_the_catalog() {
    let mut h = app(&format!("{BOX}\ncomponent {{\"object\": \"Table\", \"variant\": \"1600 x 900\", \"at\": [3000, 3000]}}"));
    h.set_size(vec2(1800.0, 900.0));
    h.run();
    click(&mut h, P2(2000., 0.));
    let wall = h.state().screen(P2(2000., 0.));
    assert!(offered(&mut h, wall, &["Edit Object"]).is_empty());
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    click(&mut h, P2(3800.0, 3000.0));
    let at = h.state().screen(P2(3000., 3000.));
    assert_eq!(offered(&mut h, at, &["Edit Object"]), ["Edit Object"]);
    choose_item(&mut h, "Edit Object");
    assert_eq!(open_object(&h).as_deref(), Some("Table"));
    press(&mut h, "Close Object");
    key(&mut h, Key::Escape);
    h.state_mut().set_tool(Tool::Component);
    h.state_mut().open_element_settings();
    h.run();
    assert!(h.query_by_label("Starter Library").is_some());
    assert!(h.query_by_label("Create object…").is_some());
}
