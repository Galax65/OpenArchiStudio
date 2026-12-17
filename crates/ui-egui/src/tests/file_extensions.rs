//! Discussion 310: a project is saved as `.arch` (a typed `.bimt` kept), an object is an `.oas`, and what was
//! written under the old names (`.bimc`, an object's `.json`) still opens, in every way a file opens, and is never rewritten.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use openarchistudio_core::files;

use super::*;
use crate::OsEvent;
use crate::revit::open_extensions;

/// The system's file dialog the last press began, answered with `path`.
fn answer(h: &mut Harness<BimApp>, path: &Path) {
    let tx = crate::dialog::BEGUN.with(|b| b.borrow_mut().pop()).expect("a dialog was begun");
    tx.send(Some(vec![path.to_path_buf()])).unwrap();
    h.run();
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn save_as_names_a_project_arch_and_keeps_the_extension_typed_when_it_is_one_offered() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app(BOX);
    let ctx = h.ctx.clone();
    for (typed, saved) in [("plan", "plan.arch"), ("kept.arch", "kept.arch"), ("Up.ARCH", "Up.ARCH")] {
        h.state_mut().save_as(&ctx, None);
        answer(&mut h, &dir.path().join(typed));
        assert_eq!(h.state().session.path.as_deref(), Some(dir.path().join(saved).as_path()), "{typed}");
        assert!(dir.path().join(saved).exists(), "{saved}");
        assert!(!h.state().dirty(), "{saved} is the project's file now");
    }
    // A `.bimt` typed is a template: written, and the project still saves to its own file.
    h.state_mut().save_as(&ctx, None);
    answer(&mut h, &dir.path().join("shell.bimt"));
    assert!(dir.path().join("shell.bimt").exists());
    assert_eq!(h.state().session.path.as_deref(), Some(dir.path().join("Up.ARCH").as_path()));
}

#[test]
fn a_project_from_before_the_new_names_opens_every_way_a_file_opens_and_is_not_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    s.script(BOX).unwrap();
    let names = ["house.bimc", "house.bimcraft", "house.arch", "house.bimt", "house.bimb"];
    for name in names {
        std::fs::write(dir.path().join(name), s.model.to_json().unwrap()).unwrap();
    }
    let old = dir.path().join("house.bimc");
    let (bytes, modified) = (std::fs::read(&old).unwrap(), std::fs::metadata(&old).unwrap().modified().unwrap());
    let before = listing(dir.path());
    let mut h = app(SAMPLE);
    h.state_mut().keep_recent_in(dir.path().join("recent.json"));
    for name in names {
        let path = dir.path().join(name);
        assert!(h.state_mut().open_path(&path), "{name}: {}", h.state().status.text);
        assert_eq!(walls(&h).len(), 4, "{name}");
        // A template is let go once read: its content is a new project.
        let kept = (!name.ends_with(".bimt")).then_some(path.as_path());
        assert_eq!(h.state().session.path.as_deref(), kept, "the project keeps the file's own name");
    }
    // The system's open event, and a file dropped on the window, are the same as File > Open.
    let inbox: Rc<RefCell<Vec<OsEvent>>> = Rc::default();
    let queue = Rc::clone(&inbox);
    h.state_mut().os_events = Some(Box::new(move || queue.borrow_mut().drain(..).collect()));
    h.state_mut().session.execute("wall", &json!({"points": [[0, 0], [0, 9000]]})).unwrap();
    inbox.borrow_mut().push(OsEvent::Open(old.clone()));
    h.run();
    press(&mut h, "Don't Save");
    assert_eq!(walls(&h).len(), 4);
    assert_eq!(h.state().session.path.as_deref(), Some(old.as_path()));
    let recent: Vec<String> = h.state().recent.labels();
    for name in names {
        // A template is listed among the templates New offers, not the recent projects.
        let listed = if name.ends_with(".bimt") { h.state().templates().labels() } else { recent.clone() };
        assert!(listed.iter().any(|r| r == name), "{name} is listed: {listed:?}");
    }
    assert_eq!(recent[0], "house.bimc", "opened last, so first");
    assert_eq!(std::fs::read(&old).unwrap(), bytes);
    assert_eq!(std::fs::metadata(&old).unwrap().modified().unwrap(), modified);
    let mut after = listing(dir.path());
    after.retain(|n| n != "recent.json");
    assert_eq!(after, before, "nothing renamed, nothing made beside it");
    h.state_mut().session.execute("wall", &json!({"points": [[0, 0], [0, 9000]]})).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().save(&ctx, None);
    answer(&mut h, &dir.path().join("converted.bimc"));
    assert_eq!(h.state().session.path, Some(dir.path().join("converted.arch")));
    assert_eq!(std::fs::read(&old).unwrap(), bytes);
}

#[test]
fn the_open_and_link_dialogs_list_every_project_extension_and_the_object_dialogs_both_of_theirs() {
    let open = open_extensions(false);
    for e in ["arch", "bimt", "bimb", "bimc", "revcraft", "ifc", "pln"] {
        assert!(open.contains(&e), "File > Open lists .{e}: {open:?}");
    }
    assert_eq!(open[0], "arch", "the project's own comes first");
    let link = crate::links::link_extensions();
    for e in ["arch", "bimt", "bimc", "ifc"] {
        assert!(link.contains(&e), "Link Model lists .{e}: {link:?}");
    }
    assert_eq!(files::OBJECT_SOURCES, ["oas", "bimf", "json"], "Save Object offers the first and all three open");
}

/// An object file as Save Object writes one, under `name`.
fn stool(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let mut s = Session::new();
    s.execute(
        "object",
        &json!({"name": "Stool", "category": "furniture", "types": {"Low": {}},
                "forms": [{"profile": [[0, 0], [400, 0], [400, 400], [0, 400]], "to": 450}]}),
    )
    .unwrap();
    // An original legacy fixture, independent of the current writer.
    let mut definition = json!(&s.model.objects["Stool"]);
    definition["name"] = json!("Stool");
    std::fs::write(&path, serde_json::to_vec(&definition).unwrap()).unwrap();
    if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("bimf")) {
        assert!(s.execute("object", &json!({"name":"Stool","save":path})).is_err());
    }
    path
}

#[test]
fn a_bimf_file_the_system_opens_is_an_object_document_and_leaves_an_unsaved_project_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = stool(dir.path(), "Stool.bimf");
    let mut h = app(BOX);
    let inbox: Rc<RefCell<Vec<OsEvent>>> = Rc::default();
    let queue = Rc::clone(&inbox);
    h.state_mut().os_events = Some(Box::new(move || queue.borrow_mut().drain(..).collect()));
    h.state_mut().session.execute("wall", &json!({"points": [[0, 0], [0, 9000]]})).unwrap();
    assert!(h.state().dirty());
    inbox.borrow_mut().push(OsEvent::Open(file.clone()));
    h.run();
    assert_eq!(h.state().active_object().map(|ed| ed.title().to_string()).as_deref(), Some("Stool"));
    assert!(h.query_by_label_contains("Save changes").is_none(), "the project is not replaced, so it is not asked about");
    assert_eq!(walls(&h).len(), 5);
    // The same file through File > Open's path, with the project behind it as it was.
    let mut h = app(BOX);
    assert!(h.state_mut().open_path(&file), "{}", h.state().status.text);
    assert_eq!(h.state().active_object().map(|ed| ed.title().to_string()).as_deref(), Some("Stool"));
    assert_eq!(walls(&h).len(), 4);
    // The object an earlier version saved, a `.json`, is still an object to open from the Object Editor.
    let old = stool(dir.path(), "Old Stool.json");
    let mut h = app(BOX);
    h.state_mut().open_object_file(&old);
    assert_eq!(h.state().active_object().map(|ed| ed.title().to_string()).as_deref(), Some("Stool"));
}

#[test]
fn a_project_is_compressed_by_default_and_opens_either_way_and_the_choice_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    let mut h = app(BOX);
    h.state_mut().use_settings(settings.clone());
    assert!(h.state().compressed_save);
    let zipped = dir.path().join("zipped.arch");
    assert!(h.state_mut().save_to(&zipped));
    assert!(files_zipped(&zipped));
    h.state_mut().compressed_save = false;
    h.run();
    let plain = dir.path().join("plain.arch");
    assert!(h.state_mut().save_to(&plain));
    assert!(!files_zipped(&plain));
    // An export takes no such choice.
    let ifc = dir.path().join("box.ifc");
    assert!(h.state_mut().save_to(&ifc));
    assert!(std::fs::read_to_string(&ifc).unwrap().starts_with("ISO-10303-21"));
    // Both open, in a window whose setting is either.
    for (path, on) in [(&plain, true), (&zipped, false)] {
        let mut again = app("");
        again.state_mut().compressed_save = on;
        assert!(again.state_mut().open_path(path), "{}", again.state().status.text);
        assert_eq!(walls(&again).len(), 4, "{}", path.display());
    }
    // Kept in the user's settings, for the next start.
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(kept["compressed_save"], json!(false));
    let mut next = app("");
    next.state_mut().use_settings(settings);
    assert!(!next.state().compressed_save);
}

fn files_zipped(path: &Path) -> bool {
    openarchistudio_core::project_file::is_zip(&std::fs::read(path).unwrap())
}

/// Issue 566: a file naming a line pattern it doesn't hold opens (the reference draws solid), the note says what was
/// replaced, and the note can be copied, so a bug report can quote it.
#[test]
fn a_file_missing_a_line_pattern_opens_and_its_note_says_what_was_replaced_and_can_be_copied() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    s.script(BOX).unwrap();
    s.execute("line_pattern", &json!({"name": "Chain", "segments": [{"dash": 4}, {"space": 1}]})).unwrap();
    s.execute("grid_type", &json!({"name": "Zig", "like": "Grid - ISO 128", "line_pattern": "Chain"})).unwrap();
    let path = dir.path().join("house.arch");
    s.execute("save", &json!({"path": path})).unwrap();
    let mut file: Value = serde_json::from_str(&openarchistudio_core::project_file::read_to_string(&path).unwrap()).unwrap();
    file["line_patterns"].as_object_mut().unwrap().remove("Chain");
    std::fs::write(&path, file.to_string()).unwrap();
    let mut h = app(BOX);
    assert!(h.state_mut().open_path(&path), "the file opens: {}", h.state().status.text);
    let said = h.state().status.text.clone();
    assert!(said.contains("line pattern `Chain` was replaced with Solid"), "{said}");
    h.run();
    // The toolbar has its own Copy button. The note sits at the bottom of the view.
    h.get_all_by_label("Copy").max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    h.run();
    assert!(h.query_by_label("Copied").is_some(), "the note's button says it was pressed");
    press(&mut h, "Dismiss");
    assert!(h.state().status.text.is_empty());
}

/// Settings > Files with Compressed save, for a person to look at: `OPENARCHISTUDIO_SETTINGS_DUMP=<folder>` writes it light and dark.
#[test]
fn compressed_save_screenshots() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_SETTINGS_DUMP") else { return };
    std::fs::create_dir_all(&folder).unwrap();
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let mut h = app(BOX);
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        h.state_mut().settings_page = Some(crate::settings::Page::Files);
        h.run();
        h.render().unwrap().save(Path::new(&folder).join(format!("settings-files-{look}.png"))).unwrap();
    }
}
