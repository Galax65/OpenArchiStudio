use openarchistudio_core::central::Replica;
use openarchistudio_core::central::folder::Folder;
use openarchistudio_core::engine::Session;
use serde_json::json;
use std::fs;
use std::path::Path;

fn empty_files(root: &Path) -> bool {
    fs::read_dir(root.join("files")).unwrap().next().is_none()
}

#[test]
fn staged_imports_keep_their_default_names_after_push() {
    let root = tempfile::tempdir().unwrap();
    let input_dir = tempfile::tempdir().unwrap();
    let mut folder = Folder::create_at(root.path(), (*Session::new().model).clone()).unwrap();
    let mut replica = Replica::join_folder(&folder, "author").unwrap();
    let wall = replica.run("wall", &json!({"points":[[0,0],[3000,0]]})).unwrap();
    let scan_name = wall["ids"][0].as_u64().unwrap().to_string();
    let scan_file = format!("{scan_name}.pts");
    let mut pixmap = tiny_skia::Pixmap::new(4, 4).unwrap();
    pixmap.fill(tiny_skia::Color::WHITE);
    let png = pixmap.encode_png().unwrap();
    let imports: [(&str, &str, &[u8]); 4] = [
        ("import_cad", "survey-plan.dxf", b"0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n10\n0\nENDSEC\n0\nEOF\n"),
        ("point_cloud", &scan_file, b"3\n0 0 0\n1 0 0\n0 1 1\n"),
        ("image", "@overlay.png", &png),
        ("import_mesh", "test-mesh.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 1\nf 1 2 3\n"),
    ];
    let text: String = imports
        .iter()
        .map(|(command, name, bytes)| {
            let path = input_dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            format!("{command} {}\n", json!({"path": path}))
        })
        .collect();
    let results = replica.script(&text).unwrap();
    let picture = results[2]["picture"].as_str().unwrap();
    let assert_names = |model: &openarchistudio_core::model::Model| {
        assert!(model.cads.contains_key("survey-plan"));
        assert!(model.clouds.contains_key(&scan_name));
        assert_eq!(model.images[picture].name(), "@overlay.png");
        assert!(model.objects.contains_key("test-mesh"));
    };
    assert_names(replica.model());
    assert!(!replica.pending().contains(input_dir.path().to_str().unwrap()));
    assert!(empty_files(root.path()));
    drop(input_dir);
    replica.push_to(&mut folder).unwrap().unwrap();
    assert_names(&folder.central().head());
}

#[cfg(unix)]
#[test]
fn links_cannot_escape_through_another_directory_or_a_symlink() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let folder = Folder::create_at(root.path(), (*Session::new().model).clone()).unwrap();
    let out = other.path().join("private.arch");
    fs::write(&out, openarchistudio_core::central::folder::snapshot::encode(&Session::new().model).unwrap()).unwrap();
    symlink(&out, root.path().join("links/shortcut.arch")).unwrap();
    let mut replica = Replica::join_folder(&folder, "author").unwrap();
    assert!(replica.run("link", &json!({"path":"links/shortcut.arch"})).is_err());
    assert!(replica.run("save", &json!({"path":"links/saved.arch"})).is_err());
    assert!(replica.run("point_cloud", &json!({"path":"links/scan.pts","index":true})).is_err());
    assert!(!root.path().join("links/saved.arch").exists());
    assert!(replica.pending().is_empty());
}
