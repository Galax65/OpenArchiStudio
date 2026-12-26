use openarchistudio_core::central::folder::Folder;
use openarchistudio_core::model::Model;
use std::fs;
use std::sync::Barrier;
use std::thread;

#[test]
fn initialization_recovers_an_empty_log_and_preserves_existing_files() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::create_dir(path.join("log")).unwrap();
    fs::create_dir(path.join("tmp")).unwrap();
    let existing = path.join("tmp/other-writer-staging");
    fs::write(&existing, b"other writer").unwrap();

    let log_entry = path.join("log/00000000000000000001.json");
    fs::write(&log_entry, b"existing log").unwrap();
    assert!(Folder::initialize_at(path, Model::new("New")).is_err());
    assert_eq!(fs::read(&log_entry).unwrap(), b"existing log");
    assert!(!path.join("snapshots").exists());
    fs::remove_file(log_entry).unwrap();

    let initialized = Folder::initialize_at(path, Model::new("Recovered")).unwrap();
    assert_eq!(initialized.version(), 0);
    assert_eq!(Folder::open_at(path).unwrap().central().head().name, "Recovered");
    assert_eq!(fs::read(existing).unwrap(), b"other writer");
    assert!(Folder::initialize_at(path, Model::new("Replacement")).is_err());
    assert_eq!(Folder::open_at(path).unwrap().central().head().name, "Recovered");
    assert!(!fs::read_dir(path).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".initialize-")));
}

#[test]
fn racing_initializers_publish_only_one_project() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let start = Barrier::new(2);
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| {
            start.wait();
            Folder::initialize_at(path, Model::new("First"))
        });
        start.wait();
        let second = Folder::initialize_at(path, Model::new("Second"));
        (first.join().unwrap(), second)
    });
    let winner = match (first, second) {
        (Ok(_), Err(_)) => "First",
        (Err(_), Ok(_)) => "Second",
        _ => panic!("expected one successful initializer"),
    };
    let reopened = Folder::open_at(path).unwrap();
    assert_eq!(reopened.central().head().name, winner);
    assert!(!fs::read_dir(path).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".initialize-")));
}

#[test]
fn initialization_removes_a_new_destination_after_private_preparation_fails() {
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("share");
    let mut model = Model::new("Invalid");
    model.format += 1;

    assert!(Folder::initialize_at(&path, model).is_err());
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn initialization_probes_existing_tmp_before_publishing() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let tmp = path.join("tmp");
    fs::create_dir_all(tmp.join("probe")).unwrap();
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o500)).unwrap();
    if tempfile::NamedTempFile::new_in(&tmp).is_ok() {
        // Privileged processes can bypass the directory mode.
        return;
    }

    let result = Folder::initialize_at(path, Model::new("Unpublishable"));
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read_dir(path).unwrap().count(), 1);
    assert_eq!(fs::read_dir(tmp).unwrap().count(), 1);
}
