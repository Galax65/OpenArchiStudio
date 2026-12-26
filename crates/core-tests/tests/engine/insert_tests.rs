use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::FIRST_ID;
use openarchistudio_core::ids::Guid;
use openarchistudio_core::library::Kind;
use openarchistudio_core::model::Element;
use openarchistudio_core::view_range::Base;
use serde_json::Value;
use serde_json::json;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A box of walls with a door, saved to a file of its own: the session and the path.
fn saved(name: &str) -> (Session, String) {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    run(&mut s, "door", json!({"at": [2000, 0]}));
    run(&mut s, "grid", json!({"start": [-1000, 3000], "end": [9000, 3000]}));
    let path = std::env::temp_dir().join(format!("openarchistudio-insert-{name}-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut s, "save", json!({"path": path}));
    (s, path)
}

fn guids(s: &Session) -> Vec<Guid> {
    s.model.elements.with_guids().map(|(_, g, _)| g).collect()
}

/// Insert > Import IFC: an IFC's elements come into the project as its own, as from a project of ours. The file's project
/// information (its IfcProject) stays behind: the project has its own, and only one.
#[test]
fn an_ifc_comes_in_with_its_elements_and_the_projects_information_stays_its_own() {
    let mut a = Session::new();
    run(&mut a, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    run(&mut a, "project_info", json!({"name": "Tower", "client": "Owner"}));
    let path = std::env::temp_dir().join(format!("openarchistudio-insert-ifc-{}.ifc", std::process::id()));
    std::fs::write(&path, openarchistudio_core::ifc::export(&a.model)).unwrap();
    let mut s = Session::new();
    let level_here = s.model.guid(FIRST_ID);
    run(&mut s, "project_info", json!({"client": "Here"}));
    let r = run(&mut s, "insert", json!({"path": path.to_string_lossy()}));
    let _ = std::fs::remove_file(&path);
    let levels: Vec<Guid> = s.model.elements.values().filter_map(|e| if let Element::Wall(w) = e { Some(w.level) } else { None }).collect();
    assert_eq!(levels, vec![level_here; 4], "{r}");
    assert!(!s.model.levels().iter().any(|(_, l)| l.name == "Level 1 2"));
    assert_eq!(s.model.project_info().map(|(_, i)| i.client.as_str()), Some("Here"));
    assert_eq!(s.model.elements.values().filter(|e| matches!(e, Element::ProjectInfo(_))).count(), 1);
    assert_eq!(s.model.check(), Ok(()));
    // Into a project with none, the file's comes too: it had nothing else to say.
    let path = std::env::temp_dir().join(format!("openarchistudio-insert-ifc2-{}.ifc", std::process::id()));
    std::fs::write(&path, openarchistudio_core::ifc::export(&a.model)).unwrap();
    let mut s = Session::new();
    run(&mut s, "insert", json!({"path": path.to_string_lossy()}));
    let _ = std::fs::remove_file(&path);
    assert_eq!(s.model.project_info().map(|(_, i)| i.client.as_str()), Some("Owner"));
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn a_file_inserted_into_itself_comes_in_as_copies_with_new_ids_and_new_guids_pointing_at_each_other() {
    let (mut s, path) = saved("self");
    let before = guids(&s);
    let n = s.model.elements.len();
    let r = run(&mut s, "insert", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    assert_eq!(s.model.elements.len(), 2 * n, "all of it, again");
    let ids = r["ids"].as_object().unwrap();
    assert_eq!(ids.len(), n);
    // Every id was taken, so each came in under a new one past the last; every GUID was here, so each is a copy.
    for (there, here) in ids {
        assert!(here.as_u64().unwrap() > there.parse::<u64>().unwrap() && here.as_u64().unwrap() >= FIRST_ID + n as u64);
    }
    assert_eq!(r["copies"].as_array().unwrap().len(), n);
    let after = guids(&s);
    assert!(before.iter().all(|g| after.contains(g)), "the originals keep theirs");
    // The copied door is in the copied wall, which stands on the copied level, renamed apart.
    let door = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Door(_))).map(|(id, _)| *id).max().unwrap();
    let Some(Element::Door(d)) = s.model.elements.get(door) else { panic!() };
    let wall = s.model.wall(d.host).unwrap();
    assert!(!before.contains(&d.host) && !before.contains(&wall.level));
    assert_eq!(s.model.level(wall.level).unwrap().name, "Level 1 2");
    assert_eq!(s.model.check(), Ok(()));
    run(&mut s, "undo", json!({}));
    assert_eq!(s.model.elements.len(), n, "one undo step");
}

#[test]
fn elements_of_another_project_keep_their_guids_take_new_ids_where_taken_and_stand_on_levels_of_the_same_name() {
    let (other, path) = saved("other");
    let mut s = Session::new();
    let level_here = s.model.guid(FIRST_ID);
    // Both projects number from 100000: this one's ids are taken.
    for x in 0..6 {
        run(&mut s, "grid", json!({"start": [x * 1000, -9000], "end": [x * 1000, -8000]}));
    }
    let door = other.model.elements.iter().find(|(_, e)| matches!(e, Element::Door(_))).map(|(id, _)| *id).unwrap();
    let r = run(&mut s, "insert", json!({"path": path, "ids": [door]}));
    // The door brings its wall, which stands on Level 1: this project's.
    assert_eq!(r["ids"].as_object().unwrap().len(), 2, "{r}");
    assert_eq!(r["copies"], json!([]));
    let here = r["ids"][door.to_string()].as_u64().unwrap();
    assert_ne!(here, door, "its id was taken");
    assert_eq!(s.model.guid(here), other.model.guid(door), "a GUID is the element's for good");
    let Some(Element::Door(d)) = s.model.elements.get(here).cloned() else { panic!() };
    assert_eq!(s.model.wall(d.host).unwrap().level, level_here);
    assert_eq!(s.model.levels().len(), 2, "no level came in");
    assert!(s.model.check().is_ok());
    // Inserted again, the grid is here already: a copy, with a GUID of its own, named apart (as the first was, from
    // this project's grids).
    let grid = other.model.elements.iter().find(|(_, e)| matches!(e, Element::Grid(_))).map(|(id, _)| *id).unwrap();
    let name_there = match other.model.elements.get(grid) {
        Some(Element::Grid(g)) => g.name.clone(),
        _ => panic!(),
    };
    let first = run(&mut s, "insert", json!({"path": path, "ids": [grid]}))["ids"][grid.to_string()].as_u64().unwrap();
    let again = run(&mut s, "insert", json!({"path": path, "ids": [grid]}));
    let _ = std::fs::remove_file(&path);
    let copy = again["ids"][grid.to_string()].as_u64().unwrap();
    assert_eq!(again["copies"], json!([copy]));
    assert_eq!(s.model.guid(first), other.model.guid(grid));
    assert_ne!(s.model.guid(copy), s.model.guid(first));
    let name = |id| match s.model.elements.get(id) {
        Some(Element::Grid(g)) => g.name.clone(),
        _ => panic!(),
    };
    assert!(name(first).starts_with(&name_there) && name(copy).starts_with(&name_there) && name(copy) != name(first));
}

#[test]
fn what_isnt_there_or_isnt_a_project_is_refused() {
    let mut s = Session::new();
    assert!(s.execute("insert", &json!({})).unwrap_err().contains("`path`"));
    assert!(s.execute("insert", &json!({"path": "/nowhere/x.arch"})).is_err());
    let (_, path) = saved("missing");
    let e = s.execute("insert", &json!({"path": path, "ids": [5]})).unwrap_err();
    let _ = std::fs::remove_file(&path);
    assert!(e.contains("no element 5"), "{e}");
}

/// A whole file stands on this project's levels of the same name, as part of one does; a level of another name comes in.
#[test]
fn a_whole_file_stands_on_levels_of_the_same_name_and_brings_the_others() {
    let (mut other, path) = saved("whole");
    run(&mut other, "level", json!({"name": "Mezzanine", "elevation": 1500}));
    run(&mut other, "save", json!({"path": path}));
    let mut s = Session::new();
    let level_here = s.model.guid(FIRST_ID);
    let names = |s: &Session| s.model.levels().into_iter().map(|(_, l)| l.name.clone()).collect::<std::collections::BTreeSet<_>>();
    let mut want = names(&s);
    let r = run(&mut s, "insert", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    want.insert("Mezzanine".into());
    assert_eq!(names(&s), want, "{r}");
    let levels: Vec<Guid> = s.model.elements.values().filter_map(|e| if let Element::Wall(w) = e { Some(w.level) } else { None }).collect();
    assert_eq!(levels, vec![level_here; 4]);
    assert_eq!(r["copies"], json!([]));
    assert_eq!(s.model.check(), Ok(()));
}

fn insert_file(s: &mut Session, other: &mut Session) -> Result<Value, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.arch");
    run(other, "save", json!({"path": path}));
    s.execute("insert", &json!({"path": path}))
}

#[test]
fn whole_file_library_comes_in_without_any_elements() {
    let mut other = Session::new();
    let name = "Library Wall";
    run(&mut other, "type", json!({"category": "wall", "name": name, "thickness": 225}));
    let kind = Kind::Type("wall".into());
    let guid = other.model.library.guid(&kind, name).unwrap();
    let mut s = Session::new();
    let r = insert_file(&mut s, &mut other).unwrap();
    assert_eq!(r["ids"], json!({}));
    assert_eq!(r["copies"], json!([]));
    assert!(r["library"].as_array().unwrap().contains(&json!(format!("{}: {name}", kind.label()))), "{r}");
    assert_eq!(s.model.library.guid(&kind, name), Some(guid));
}

#[test]
fn whole_file_keeps_levels_with_sheet_plans_or_primaries() {
    let cases = ["sheet", "primary"].map(|case| {
        let mut s = Session::new();
        let mut other = Session::new();
        let expected = [(&mut s, "Plan Here"), (&mut other, "Plan There")].map(|(project, name)| {
            let level = project.model.guid(FIRST_ID);
            let (kind, params, sheet) = if case == "sheet" {
                let id = run(project, "sheet", json!({}))["id"].as_u64().unwrap();
                ("place", json!({"sheet": id, "view": FIRST_ID}), Some(project.model.guid(id)))
            } else {
                ("rename", json!({"level": FIRST_ID, "rename": name}), None)
            };
            let id = run(project, kind, params)["id"].as_u64().unwrap();
            (project.model.guid(id), level, sheet, name)
        });
        let inserted = insert_file(&mut s, &mut other);
        (case, s, expected, inserted)
    });
    for (case, s, expected, inserted) in cases {
        inserted.unwrap_or_else(|err| panic!("{case}: {err}"));
        for ((view, level, sheet, name), datum) in expected.into_iter().zip(["Level 1", "Level 1 2"]) {
            assert_eq!(s.model.level(level).unwrap().name, datum);
            match (s.model.elements.get(view), sheet) {
                (Some(Element::Viewport(v)), Some(sheet)) => {
                    assert_eq!((v.view, v.sheet), (level, sheet));
                    assert!(s.model.sheet(sheet).is_some());
                }
                (Some(Element::PlanView(v)), None) => {
                    assert!(v.primary);
                    assert_eq!((v.level, v.name.as_str()), (level, name));
                }
                _ => panic!("{case}: missing view"),
            }
        }
    }
}

#[test]
fn whole_file_remaps_a_reused_level_in_both_range_and_override() {
    let mut other = Session::new();
    let id = run(&mut other, "level", json!({"name": "Mezzanine", "elevation": 1500}))["id"].as_u64().unwrap();
    run(&mut other, "modify", json!({"id": id, "view_range": {"depth_from": {"level": FIRST_ID}}}));
    run(&mut other, "graphics", json!({"view": id, "elements": {FIRST_ID.to_string(): {"halftone": true}}}));
    let mut s = Session::new();
    insert_file(&mut s, &mut other).unwrap();
    let level = s.model.level(other.model.guid(id)).unwrap();
    let here = s.model.guid(FIRST_ID);
    assert_eq!(level.view_range.depth_from, Base::Level(here));
    assert!(level.graphics.elements[&here].halftone);
}

#[test]
fn whole_file_keeps_levels_at_a_different_elevation() {
    for elevation in [0.5, 2000.0] {
        let mut other = Session::new();
        run(&mut other, "level", json!({"name": "Mezzanine", "elevation": 1500}));
        let wall = run(&mut other, "wall", json!({"points": [[0, 0], [4000, 0]], "top_level": "Mezzanine"}));
        let wall = other.model.guid(wall["ids"][0].as_u64().unwrap());
        let mut s = Session::new();
        run(&mut s, "modify", json!({"id": FIRST_ID, "elevation": elevation}));
        insert_file(&mut s, &mut other).unwrap();
        let wall = s.model.wall(wall).unwrap();
        assert_eq!(s.model.level(wall.level).unwrap().elevation, 0.0);
        assert_eq!(s.model.level(wall.top_level.unwrap()).unwrap().elevation, 1500.0);
        assert_eq!(s.model.level(FIRST_ID).unwrap().elevation, elevation);
    }
}

#[test]
fn a_camera_view_comes_in_with_its_camera_and_its_own_name() {
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    let made = run(&mut other, "camera", json!({"eye": [-5000.0, -4000.0, 1600.0], "target": [4000.0, 3000.0, 1200.0], "lens": 24}));
    let camera_there = made["id"].as_u64().unwrap();
    let path = std::env::temp_dir().join(format!("openarchistudio-insert-camera-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    // This project already has a Camera 1, so the inserted one is named apart.
    let mut s = Session::new();
    run(&mut s, "camera", json!({"eye": [0.0, -9000.0, 1700.0], "target": [4000.0, 3000.0, 1000.0]}));
    let r = run(&mut s, "insert", json!({"path": path, "ids": [camera_there]}));
    let _ = std::fs::remove_file(&path);
    let here = r["ids"][camera_there.to_string()].as_u64().unwrap();
    let Some(Element::View3D(v)) = s.model.elements.get(here) else { panic!("the camera view came in") };
    assert_eq!(
        v.camera,
        Some(openarchistudio_core::model::ViewCamera { eye: [-5000.0, -4000.0, 1600.0], target: [4000.0, 3000.0, 1200.0] })
    );
    assert_eq!(v.perspective.filter(|p| p.on).map(|p| p.lens), Some(24.0));
    assert!(v.name.starts_with("Camera 1") && v.name != "Camera 1", "named apart from this project's: {}", v.name);
    assert_eq!(s.model.check(), Ok(()));
}

#[test]
fn a_model_group_comes_in_with_its_type_apart_from_another_of_its_name_here() {
    let group = |s: &mut Session, points: Value| {
        let walls = run(s, "wall", json!({"points": points}))["ids"].clone();
        run(s, "create_group", json!({"ids": walls}))["id"].as_u64().unwrap()
    };
    let mut other = Session::new();
    let there = group(&mut other, json!([[0, 0], [4000, 0], [4000, 3000]]));
    let path = std::env::temp_dir().join(format!("openarchistudio-insert-group-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    // This project has a Model Group 1 of its own, of one wall: the other's comes in as Model Group 1 2, its walls with it.
    let mut s = Session::new();
    group(&mut s, json!([[0, -9000], [2000, -9000]]));
    let r = run(&mut s, "insert", json!({"path": path, "ids": [there]}));
    let _ = std::fs::remove_file(&path);
    let here = r["ids"][there.to_string()].as_u64().unwrap();
    let Some(Element::ModelGroup(g)) = s.model.elements.get(here) else { panic!("the group came in: {r}") };
    assert_eq!(g.type_name, "Model Group 1 2");
    assert_eq!(s.model.model_groups["Model Group 1 2"].members.len(), 2);
    assert_eq!(s.model.model_groups["Model Group 1"].members.len(), 1, "this project's own stays as it was");
    assert_eq!(openarchistudio_core::groups::members(&s.model, here).len(), 2);
    assert_eq!(openarchistudio_core::groups::conflicts(&s.model, here), Vec::<String>::new());
    assert_eq!(s.model.check(), Ok(()));
}
