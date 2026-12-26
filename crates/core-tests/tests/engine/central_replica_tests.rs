use openarchistudio_core::central::{Replica, folder};
use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use serde_json::json;

fn shared() -> (tempfile::TempDir, folder::Folder, [Id; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new();
    let walls = [1000, 4000].map(|y| {
        let id = session.model.next_id;
        session.execute("wall", &json!({"points": [[0, y], [3000, y]]})).unwrap();
        id
    });
    let folder = folder::Folder::create_at(dir.path(), (*session.model).clone()).unwrap();
    (dir, folder, walls)
}

fn wall_y(model: &Model, id: Id) -> f64 {
    let Some(Element::Wall(wall)) = model.elements.get(id) else { panic!("missing wall {id}") };
    wall.start.1
}

#[test]
fn undo_pending_replays_settings_and_remaps_references_on_its_base() {
    let (_dir, mut folder, _) = shared();
    let mut replica = Replica::join(folder.central(), "writer");
    let phases = replica.model().phases.clone();
    replica.run("phase", &json!({"now": phases[1]})).unwrap();
    // This context outlives that push, so no pending phase line supplies it to the next batch.
    replica.push_to(&mut folder).unwrap().unwrap();
    let context = replica.made_in();
    replica.run("material", &json!({"name": "Survey stone", "density": 2200})).unwrap();
    replica
        .script(
            r#"@wall = wall {"points": [[0, 7000], [3000, 7000]]}
move {"ids": ["@wall.ids.0"], "by": [0, 5]}"#,
        )
        .unwrap();
    replica.run("phase", &json!({"now": phases[0]})).unwrap();
    assert_ne!(replica.made_in(), context);

    let version = replica.version();
    replica.undo_pending().unwrap();
    assert_eq!(replica.version(), version);
    assert_eq!(replica.made_in(), context);
    assert_eq!(replica.model().materials["Survey stone"].density, 2200.0);
    assert_eq!(replica.replies().len(), 3);
    let wall = replica.replies()[1]["ids"][0].as_u64().unwrap();
    assert_eq!(wall_y(replica.model(), wall), 7005.0);
    let guid = replica.model().elements.guid(wall).unwrap();
    replica.run("move", &json!({"ids": [guid], "by": [0, 7]})).unwrap();
    assert!(replica.pending().lines().last().unwrap().contains("@s0_wall.ids.0"));
    let accepted = replica.push_to(&mut folder).unwrap().unwrap();
    let written = accepted.results[1]["ids"][0].as_u64().unwrap();
    assert_eq!(wall_y(&folder.central().head(), written), 7012.0);
    assert_eq!(folder.central().history().last().unwrap().made_in, context);

    replica.run("move", &json!({"ids": [written], "by": [0, 1]})).unwrap();
    replica.undo_pending().unwrap();
    assert_eq!(wall_y(replica.model(), written), 7012.0);
    assert_eq!(replica.made_in(), context);
    assert!(replica.pending().is_empty() && replica.replies().is_empty());
    assert!(replica.pending_in.is_none() && replica.made.is_empty() && replica.made_guids.is_empty());
}

#[test]
fn folder_replicas_rebase_disjoint_pushes_and_pull_pending_work() {
    let (dir, mut first, [wall, other]) = shared();
    let mut second = folder::Folder::open_at(dir.path()).unwrap();
    let mut a = Replica::join(first.central(), "writer-a");
    let mut b = Replica::join(second.central(), "writer-b");
    a.run("move", &json!({"ids": [wall], "by": [0, 10]})).unwrap();
    b.run("move", &json!({"ids": [other], "by": [0, 20]})).unwrap();
    assert_eq!(a.push_to(&mut first).unwrap().unwrap().version, 1);
    a.run("move", &json!({"ids": [wall], "by": [0, 5]})).unwrap();
    let pending = a.pending();
    let accepted = b.push_to(&mut second).unwrap().unwrap();
    assert_eq!(accepted.version, 2);
    assert_eq!(accepted.rebased_over, [(1, "writer-a".to_string())]);
    assert!(b.pending().is_empty());
    assert_eq!(wall_y(b.model(), wall), 1010.0);
    assert_eq!(wall_y(b.model(), other), 4020.0);

    let changes = a.pull_from(&mut first).unwrap();
    assert_eq!(changes.iter().map(|entry| entry.version).collect::<Vec<_>>(), [2]);
    assert_eq!(a.version(), 2);
    assert_eq!(a.pending(), pending);
    assert_eq!(wall_y(a.model(), wall), 1015.0);
    assert_eq!(wall_y(a.model(), other), 4020.0);
    assert_eq!(wall_y(&first.central().head(), wall), 1010.0);
}
