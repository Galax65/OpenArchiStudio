//! A project is an `.arch` and its backup a `.bimb`, a template a `.bimt` and an object an `.oas`; the `.bimc` and
//! `.autosave.bimcraft` of earlier versions are still read and still found, and opening one never rewrites it (discussion 310).
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use crate::autosave::{Backup, Notice, Worker, backup_path, old_backup_path};
use crate::engine::Session;
use crate::files;

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openarchistudio-extension-test-{}", crate::ids::Guid::new()));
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
    assert_eq!((files::PROJECT, files::BACKUP, files::TEMPLATE, files::OBJECT), ("arch", "bimb", "bimt", "oas"));
    assert_eq!(files::file_name("House", files::PROJECT), "House.arch");
    assert_eq!(files::file_name("A/B\\C", files::OBJECT), "A-B-C.oas", "a name has no path in it");
    for e in ["arch", "bimt", "bimb", "bimc", "bimcraft", "revcraft", "ARCH", "BimC"] {
        assert!(files::is_project(Path::new(&format!("/x/a.{e}"))), "{e}");
    }
    for e in ["ifc", "bimf", "json", "rvt", "archs", "bimp", "png"] {
        assert!(!files::is_project(Path::new(&format!("/x/a.{e}"))), "{e}");
    }
    assert!(!files::is_project(Path::new("/x/bimc")));
    // A path typed in a save dialog keeps one of the extensions offered, else gets the first.
    let named = |path: &str, offered: &[&str]| files::named(PathBuf::from(path), offered);
    assert_eq!(named("/x/plan", &files::SAVED), PathBuf::from("/x/plan.arch"));
    assert_eq!(named("/x/plan.ARCH", &files::SAVED), PathBuf::from("/x/plan.ARCH"));
    assert_eq!(named("/x/plan.bimt", &files::SAVED), PathBuf::from("/x/plan.bimt"));
    assert_eq!(named("/x/plan.png", &["ifc"]), PathBuf::from("/x/plan.ifc"));
    assert_eq!(named("/x/plan", &[]), PathBuf::from("/x/plan"), "nothing offered, nothing added");
    // An `.oas` or `.bimf` is known for an object at sight: a `.json` may be anything, and one that was a project opens as one.
    assert_eq!(files::OBJECT_SOURCES, ["oas", "bimf", "json"]);
    assert!(files::is_object_source(Path::new("/x/a.OAS")));
    assert!(files::is_object_source(Path::new("/x/a.bimf")) && files::is_object_source(Path::new("/x/a.BIMF")));
    assert!(!files::is_object_source(Path::new("/x/a.json")) && !files::is_object_source(Path::new("/x/a.arch")));
}

#[test]
fn the_commands_say_arch_and_still_name_the_old_extension() {
    let params = |id: &str| crate::commands::ALL.iter().find(|c| c.id == id).map(|c| c.params).unwrap();
    for id in ["open", "insert", "link", "save"] {
        assert!(params(id).contains(".arch"), "{id}: {}", params(id));
    }
    assert!(params("object").contains(".bimf"), "{}", params("object"));
    assert!(params("object_export").contains(".oaslib"));
    for removed in ["family", "family_parameter_add", "family_parameter_transfer"] {
        assert!(crate::engine::find(removed).is_none());
    }
}

#[test]
fn a_backup_is_a_bimb_beside_its_project_and_the_old_name_is_known() {
    assert_eq!(backup_path(Path::new("/p/house.arch")), PathBuf::from("/p/house.arch.bimb"));
    assert_eq!(old_backup_path(Path::new("/p/house.bimc")), PathBuf::from("/p/house.bimc.autosave.bimcraft"));
}

#[test]
fn every_project_extension_saves_and_opens_and_an_old_file_is_left_as_it_was() {
    let dir = dir();
    let mut s = Session::new();
    s.execute("wall", &json!({"points": [[0, 0], [4000, 0]]})).unwrap();
    let text = s.model.to_json().unwrap();
    let compact = s.model.to_archive_json().unwrap();
    assert!(compact.contains("\"catalog_refs\""));
    for ext in ["arch", "bimt"] {
        let path = dir.join(format!("house.{ext}"));
        s.execute("save", &json!({"path": path})).unwrap();
        let disk = crate::project_file::read_to_string(&path).unwrap();
        assert_eq!(&disk, if ext == "arch" { &compact } else { &text }, "{ext}");
        let mut opened = Session::new();
        opened.execute("open", &json!({"path": path})).unwrap();
        assert_eq!(opened.model.to_json().unwrap(), text, "{ext}");
        // A template is read and let go: what it holds is a new project, with no file of its own.
        let kept = (ext != "bimt").then_some(&path);
        assert_eq!(opened.path.as_ref(), kept, "{ext}");
    }
    // A project from before: read through every way a file is read, and never renamed or rewritten for it.
    let old = dir.join("before.bimc");
    std::fs::write(&old, &text).unwrap();
    let (bytes, modified) = (std::fs::read(&old).unwrap(), std::fs::metadata(&old).unwrap().modified().unwrap());
    let names = || {
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let before = names();
    let mut opened = Session::new();
    opened.execute("open", &json!({"path": old})).unwrap();
    assert_eq!(opened.path.as_ref(), Some(&old));
    assert!(opened.execute("save", &json!({})).unwrap_err().contains(".arch"));
    let mut other = Session::new();
    other.execute("insert", &json!({"path": old})).unwrap();
    let walls = |s: &Session| s.model.elements.values().filter(|e| matches!(e, crate::model::Element::Wall(_))).count();
    assert_eq!(walls(&other), 1, "Insert from File reads the old extension");
    other.execute("link", &json!({"path": old})).unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), bytes);
    assert_eq!(std::fs::metadata(&old).unwrap().modified().unwrap(), modified);
    assert_eq!(names(), before, "nothing was written beside it");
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
    let template = dir.join("office.bimt");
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
fn recovery_finds_the_backup_of_either_name_beside_a_project_or_among_the_untitled() {
    let dir = dir();
    let write = |path: &Path| Session::new().execute("autosave", &json!({"path": path})).unwrap();
    std::fs::create_dir_all(dir.join("temp")).unwrap();
    let mut worker = Worker::start(dir.join("temp"), || {}).unwrap();
    let project = dir.join("house.bimc");
    assert!(found(&mut worker, Some(project.clone())).is_empty());
    write(&old_backup_path(&project));
    let keep = |project: &Path, path: PathBuf| Backup { path, project: Some(project.to_path_buf()) };
    assert_eq!(found(&mut worker, Some(project.clone())), [keep(&project, old_backup_path(&project))], "a backup an earlier version made");
    let project = dir.join("barn.arch");
    write(&backup_path(&project));
    assert_eq!(found(&mut worker, Some(project.clone())), [keep(&project, backup_path(&project))]);
    // Both beside one project: the new one first, then the old.
    write(&old_backup_path(&project));
    assert_eq!(
        found(&mut worker, Some(project.clone())),
        [keep(&project, backup_path(&project)), keep(&project, old_backup_path(&project))]
    );
    // Untitled work: in the temporary folder, under either name.
    let temp = dir.join("temp");
    let (new, old) = (backup_path(&temp.join("untitled-a")), old_backup_path(&temp.join("untitled-b")));
    assert_eq!(new.file_name().unwrap(), "untitled-a.bimb");
    write(&new);
    write(&old);
    std::fs::write(temp.join("untitled-c.bimb.lock.txt"), b"").unwrap();
    let paths: Vec<PathBuf> = found(&mut worker, None).into_iter().map(|b| b.path).collect();
    assert_eq!(paths, [new, old]);
    std::fs::remove_dir_all(dir).unwrap();
}
