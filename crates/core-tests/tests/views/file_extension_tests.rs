//! Native file names, lifecycle, links, and recovery.
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use openarchistudio_core::autosave::{Backup, Notice, Worker, backup_path};
use openarchistudio_core::engine::Session;
use openarchistudio_core::files;

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openarchistudio-extension-test-{}", openarchistudio_core::ids::Guid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn found(worker: &mut Worker, project: Option<PathBuf>) -> Vec<Backup> {
    worker.discover(project, 1).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match worker.poll() {
            Some(Notice::Discovered { result, .. }) => return result.unwrap(),
            Some(other) => panic!("{other:?}"),
            None => {}
        }
        assert!(std::time::Instant::now() < deadline, "worker did not reply");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_project_saves_as_arch_and_the_names_say_what_each_extension_is() {
    assert_eq!((files::PROJECT, files::BACKUP, files::TEMPLATE, files::OBJECT), ("arch", "barch", "tarch", "oas"));
    assert_eq!(files::file_name("House", files::PROJECT), "House.arch");
    assert_eq!(files::file_name("A/B\\C", files::OBJECT), "A-B-C.oas", "a name has no path in it");
    for e in ["arch", "tarch", "barch", "ARCH", "BaRcH"] {
        assert!(files::is_project(Path::new(&format!("/x/a.{e}"))), "{e}");
    }
    for e in ["ifc", "oas", "json", "archs", "png"] {
        assert!(!files::is_project(Path::new(&format!("/x/a.{e}"))), "{e}");
    }
    assert!(!files::is_project(Path::new("/x/arch")));
    // A path typed in a save dialog keeps one of the extensions offered, else gets the first.
    let named = |path: &str, offered: &[&str]| files::named(PathBuf::from(path), offered);
    assert_eq!(named("/x/plan", &files::SAVED), PathBuf::from("/x/plan.arch"));
    assert_eq!(named("/x/plan.ARCH", &files::SAVED), PathBuf::from("/x/plan.ARCH"));
    assert_eq!(named("/x/plan.tarch", &files::SAVED), PathBuf::from("/x/plan.tarch"));
    assert_eq!(named("/x/plan.png", &["ifc"]), PathBuf::from("/x/plan.ifc"));
    assert_eq!(named("/x/plan", &[]), PathBuf::from("/x/plan"), "nothing offered, nothing added");
    assert_eq!(files::OBJECT_SOURCES, ["oas"]);
    assert!(files::is_object(Path::new("/x/a.OAS")));
    assert!(!files::is_object(Path::new("/x/a.json")) && !files::is_object(Path::new("/x/a.arch")));
}

#[test]
fn commands_describe_the_native_project_and_object_formats() {
    let params = |id: &str| openarchistudio_core::commands::ALL.iter().find(|c| c.id == id).map(|c| c.params).unwrap();
    for id in ["open", "insert", "link", "save"] {
        assert!(params(id).contains(".arch"), "{id}: {}", params(id));
    }
    assert!(params("object").contains(".oas"), "{}", params("object"));
    assert!(params("object_export").contains(".oaslib"));
    for removed in ["family", "family_parameter_add", "family_parameter_transfer"] {
        assert!(openarchistudio_core::engine::find(removed).is_none());
    }
}

#[test]
fn backups_keep_the_project_name_and_add_barch() {
    assert_eq!(backup_path(Path::new("/p/house.arch")), PathBuf::from("/p/house.arch.barch"));
}

#[test]
fn projects_and_templates_open_and_projects_link_without_modifying_the_source() {
    let dir = dir();
    let mut s = Session::new();
    s.execute("wall", &json!({"points": [[0, 0], [4000, 0]]})).unwrap();
    let text = s.model.to_json().unwrap();
    let compact = s.model.to_archive_json().unwrap();
    assert!(compact.contains("\"catalog_refs\""));
    for ext in ["arch", "tarch"] {
        let path = dir.join(format!("house.{ext}"));
        s.execute("save", &json!({"path": path})).unwrap();
        let disk = openarchistudio_core::project_file::read_to_string(&path).unwrap();
        assert_eq!(&disk, if ext == "arch" { &compact } else { &text }, "{ext}");
        let mut opened = Session::new();
        opened.execute("open", &json!({"path": path})).unwrap();
        assert_eq!(opened.model.to_json().unwrap(), text, "{ext}");
        // A template is read and let go: what it holds is a new project, with no file of its own.
        let kept = (ext != "tarch").then_some(&path);
        assert_eq!(opened.path.as_ref(), kept, "{ext}");
    }
    let source = dir.join("house.arch");
    let bytes = std::fs::read(&source).unwrap();
    let mut other = Session::new();
    other.execute("insert", &json!({"path": source})).unwrap();
    let walls = |s: &Session| s.model.elements.values().filter(|e| matches!(e, openarchistudio_core::model::Element::Wall(_))).count();
    assert_eq!(walls(&other), 1);
    other.execute("link", &json!({"path": source})).unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_template_opens_as_a_new_project_and_saving_one_keeps_the_projects_own_file() {
    let dir = dir();
    let mut s = Session::new();
    s.execute("wall", &json!({"points": [[0, 0], [4000, 0]]})).unwrap();
    let project = dir.join("house.arch");
    s.execute("save", &json!({"path": project})).unwrap();
    // Saving as a template writes it, and the project's own file is still the one Save writes.
    let template = dir.join("office.tarch");
    let reply = s.execute("save", &json!({"path": template})).unwrap();
    assert_eq!(reply["template"], true, "{reply}");
    assert_eq!(s.path.as_ref(), Some(&project), "the project keeps its own file");
    let bytes = std::fs::read(&template).unwrap();
    // Opened, it is the template's content with no file: Save asks where, and the template is never written over.
    let mut opened = Session::new();
    let reply = opened.execute("open", &json!({"path": template})).unwrap();
    assert_eq!(reply["template"], true, "{reply}");
    assert_eq!(opened.path, None);
    assert_eq!(opened.model.to_json().unwrap(), s.model.to_json().unwrap());
    assert!(opened.history().is_empty(), "nothing to undo in a new project");
    let err = opened.execute("save", &json!({})).unwrap_err();
    assert!(err.contains("`path` is required"), "{err}");
    opened.execute("wall", &json!({"points": [[0, 2000], [4000, 2000]]})).unwrap();
    opened.execute("save", &json!({"path": dir.join("new.arch")})).unwrap();
    assert_eq!(std::fs::read(&template).unwrap(), bytes, "the template is as it was");
    // Any project opens as a template when asked; a project opens as itself otherwise.
    let mut as_template = Session::new();
    let reply = as_template.execute("open", &json!({"path": project, "as_template": true})).unwrap();
    assert_eq!((reply["template"].as_bool(), as_template.path.clone()), (Some(true), None));
    let reply = as_template.execute("open", &json!({"path": project})).unwrap();
    assert_eq!((reply.get("template"), as_template.path.clone()), (None, Some(project.clone())));
    let err = as_template.execute("open", &json!({"path": project, "as_template": "yes"})).unwrap_err();
    assert!(err.contains("as_template"), "{err}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recovery_finds_only_native_backups_for_named_and_untitled_projects() {
    let dir = dir();
    let write = |path: &Path| Session::new().execute("autosave", &json!({"path": path})).unwrap();
    std::fs::create_dir_all(dir.join("temp")).unwrap();
    let mut worker = Worker::start(dir.join("temp"), || {}).unwrap();
    let project = dir.join("house.arch");
    assert!(found(&mut worker, Some(project.clone())).is_empty());
    let keep = |project: &Path, path: PathBuf| Backup { path, project: Some(project.to_path_buf()) };
    write(&backup_path(&project));
    assert_eq!(found(&mut worker, Some(project.clone())), [keep(&project, backup_path(&project))]);
    let backup = backup_path(&dir.join("temp/untitled"));
    write(&backup);
    std::fs::write(dir.join("temp/unrelated.arch"), "unrelated").unwrap();
    assert_eq!(found(&mut worker, None), [Backup { path: backup, project: None }]);
    drop(worker);
    std::fs::remove_dir_all(dir).unwrap();
}
