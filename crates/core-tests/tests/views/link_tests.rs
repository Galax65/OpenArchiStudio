use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::ids::Id;
use openarchistudio_core::link::*;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use serde_json::Value;
use serde_json::json;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A box of walls with a door, saved to a file: the path.
fn architect(name: &str) -> String {
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    run(&mut s, "door", json!({"at": [2000, 0]}));
    let path = std::env::temp_dir().join(format!("openarchistudio-link-{name}-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut s, "save", json!({"path": path}));
    path
}

fn walls(m: &Model) -> Vec<(Id, openarchistudio_core::model::Wall)> {
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Wall(w) => Some((*id, w.clone())),
            _ => None,
        })
        .collect()
}

/// What the views draw is kept from one model to the next: an edit, an undo and a redo bring it up to date (each held to the
/// one made from nothing, by [`Views::of`]'s twin), and only what a link stands on (a level, a link) makes it again.
#[test]
fn the_views_model_follows_an_edit_rather_than_bringing_every_link_in_again() {
    let path = architect("views");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "at": [20000, 0]}));
    let made = || MADE.with(std::cell::Cell::get);
    let before = made();
    let first = s.seen();
    assert_eq!(made(), before + 1, "the first is made");
    let linked: Vec<Id> = first.elements.keys().copied().filter(|id| is_linked(*id)).collect();
    assert!(!linked.is_empty());
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [5000, 0]]}))["ids"][0].as_u64().unwrap() as Id;
    let after = s.seen();
    assert!(after.elements.contains_key(wall), "the new wall is drawn");
    run(&mut s, "move", json!({"ids": [wall], "by": [0, 1000]}));
    run(&mut s, "door", json!({"at": [2500, 1000]}));
    let _ = s.seen();
    run(&mut s, "undo", json!({}));
    let _ = s.seen();
    run(&mut s, "redo", json!({}));
    let _ = s.seen();
    run(&mut s, "delete", json!({"ids": [wall]}));
    let now = s.seen();
    assert!(!now.elements.contains_key(wall), "the wall deleted is gone from the views");
    assert_eq!(made(), before + 1, "no edit of the project's own made the views' model again");
    let origin = s.views.origin_of(&s.model, linked[0]);
    assert_eq!(origin, origin_of(&s.model, linked[0]), "where a linked element comes from, kept or found again");
    assert!(origin.is_some());
    // A level is what a link's levels stand on: the views' model is made again.
    run(&mut s, "level", json!({"name": "Level 9", "elevation": 9000}));
    let _ = s.seen();
    assert_eq!(made(), before + 2);
    let _ = std::fs::remove_file(&path);
}

/// A link's elements are drawn in halftone: with a link of a hundred thousand elements, the look of every view held an
/// override for each, made again at each draw and for each snap of the pointer. The look is kept with the model and an
/// edit brings it up to date.
#[test]
fn a_views_look_is_kept_and_follows_an_edit_with_a_link() {
    let path = architect("look");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "at": [20000, 0]}));
    let level = s.model.levels()[0].0;
    let key = s.model.guid(level);
    let own = openarchistudio_core::graphics::graphics_of(&s.model, key).cloned().unwrap_or_default();
    let made = || openarchistudio_core::derived::LOOKS_MADE.with(std::cell::Cell::get);
    let seen = s.seen();
    let before = made();
    let look = openarchistudio_core::graphics::Look::with(&seen, &own);
    assert_eq!(made(), before + 1, "the first is made");
    let linked = seen
        .elements
        .keys()
        .copied()
        .find(|id| is_linked(*id) && seen.elements.get(*id).is_some_and(|e| matches!(e, Element::Wall(_))))
        .unwrap();
    assert!(look.halftone(linked), "a link's wall is a reference, in halftone");
    let _ = openarchistudio_core::graphics::Look::with(&seen, &own);
    assert_eq!(made(), before + 1, "asked again, it is kept");
    let wall = run(&mut s, "wall", json!({"points": [[0, 0], [5000, 0]]}))["ids"][0].as_u64().unwrap() as Id;
    let seen = s.seen();
    let look = openarchistudio_core::graphics::Look::with(&seen, &own);
    assert!(!look.halftone(wall), "the project's own wall is drawn as it is");
    assert!(look.halftone(linked));
    run(&mut s, "move", json!({"ids": [wall], "by": [0, 1000]}));
    let _ = openarchistudio_core::graphics::Look::with(&s.seen(), &own);
    assert_eq!(made(), before + 1, "an edit brought it up to date");
    let _ = std::fs::remove_file(&path);
}

/// The window reads a big file on a thread of its own, with its box, and hands it over: `link` and `insert` take it, once, rather
/// than read the file again.
#[test]
fn a_project_read_on_another_thread_is_what_link_and_insert_take() {
    let path = architect("ready");
    let read =
        openarchistudio_core::commands::read_project(Path::new(&path), Some(Arc::new(openarchistudio_core::progress::Progress::new())))
            .unwrap();
    let _ = std::fs::remove_file(&path);
    let mut s = Session::new();
    s.ready = Some((PathBuf::from(&path), Arc::clone(&read)));
    run(&mut s, "link", json!({"path": path}));
    assert!(s.ready.is_none(), "taken");
    assert_eq!(walls(&seen(&s.model)).len(), 4);
    // Taken once: the file is gone, so the next read of it fails.
    assert!(s.execute("link", &json!({"path": path})).is_err());
    let mut s = Session::new();
    s.ready = Some((PathBuf::from(&path), read));
    run(&mut s, "insert", json!({"path": path}));
    assert_eq!(walls(&s.model).len(), 4);
    // Another file's is left for its own command.
    s.ready = Some((PathBuf::from("/elsewhere.arch"), Arc::new(Model::new("Elsewhere"))));
    assert!(s.execute("insert", &json!({"path": path})).is_err());
    assert!(s.ready.is_some());
}

/// An IFC brings its project's information (IfcProject), and a project of ours may hold a panel schedule, a rebar detail
/// or a callout: none is built, none has a place in plan, and the link was drawn as not there at all for them.
#[test]
fn an_ifc_link_and_a_project_with_its_information_and_views_are_drawn() {
    let mut a = Session::new();
    run(&mut a, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
    run(&mut a, "project_info", json!({"name": "Tower", "number": "PN236414", "client": "Owner"}));
    let dir = std::env::temp_dir();
    let ifc = dir.join(format!("openarchistudio-link-ifc-{}.ifc", std::process::id())).to_string_lossy().into_owned();
    std::fs::write(&ifc, openarchistudio_core::ifc::export(&a.model)).unwrap();
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": ifc, "name": "Architecture"}));
    let _ = std::fs::remove_file(&ifc);
    let other = s.model.loaded.values().next().unwrap();
    assert!(other.elements.values().any(|e| matches!(e, Element::ProjectInfo(_))), "the IFC brought its project's information");
    assert_eq!(walls(&seen(&s.model)).len(), 4, "the IFC link is drawn");

    run(&mut a, "detail_view", json!({"parent": "Level 1", "region": [[-500, -500], [3000, 3000]]}));
    assert!(a.model.elements.values().any(|e| matches!(e, Element::DetailView(_))), "a callout");
    let path = dir.join(format!("openarchistudio-link-info-{}.arch", std::process::id())).to_string_lossy().into_owned();
    run(&mut a, "save", json!({"path": path}));
    let mut s = Session::new();
    // Turned, as a callout never is.
    run(&mut s, "link", json!({"path": path, "name": "Architecture", "angle": 30}));
    let _ = std::fs::remove_file(&path);
    assert_eq!(walls(&seen(&s.model)).len(), 4, "the project's link is drawn");
}

#[test]
fn a_link_is_drawn_in_the_views_and_is_not_the_projects() {
    let path = architect("seen");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "name": "Architecture", "at": [1000, 2000]}));
    let _ = std::fs::remove_file(&path);
    assert!(walls(&s.model).is_empty(), "the project has no wall of its own");
    let seen = seen(&s.model);
    let linked = walls(&seen);
    assert_eq!(linked.len(), 4);
    assert!(linked.iter().all(|(id, _)| is_linked(*id)), "{linked:?}");
    // Moved by the link's place, on the level of this project at the same height.
    let (_, w) = linked.iter().min_by(|a, b| a.1.start.0.total_cmp(&b.1.start.0)).unwrap();
    assert_eq!(w.start, P2(1000.0, 2000.0));
    let level = s.model.levels()[0].0;
    assert!(linked.iter().all(|(_, w)| seen.same(w.level, level)));
    assert_eq!(seen.levels().len(), 2, "no level came in");
    // What the project would count, check or write doesn't have it.
    assert_eq!(s.model.check(), Ok(()));
    assert!(!openarchistudio_core::ifc::export(&s.model).contains("IFCWALL"));
}

#[test]
fn a_linked_element_names_its_link() {
    let path = architect("owner");
    let mut s = Session::new();
    let a = run(&mut s, "link", json!({"path": path, "name": "A"}))["id"].as_u64().unwrap();
    let b = run(&mut s, "link", json!({"path": path, "name": "B", "at": [20_000, 0]}))["id"].as_u64().unwrap();
    let _ = std::fs::remove_file(&path);
    let seen = seen(&s.model);
    for (id, w) in walls(&seen) {
        let want = if w.start.0 >= 19_000.0 { b } else { a };
        assert_eq!(link_of(&s.model, id), Some(want));
    }
    assert_eq!(link_of(&s.model, a), None, "the link itself is the project's own");
}

#[test]
fn a_link_turns_about_its_origin() {
    let path = architect("turned");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "angle": 90}));
    let _ = std::fs::remove_file(&path);
    let seen = seen(&s.model);
    let ends: Vec<(i64, i64)> = walls(&seen).iter().map(|(_, w)| (w.end.0.round() as i64, w.end.1.round() as i64)).collect();
    // The corner (8000, 0) of the box is at (0, 8000) after a quarter turn.
    assert!(ends.contains(&(0, 8000)), "{ends:?}");
}

#[test]
fn a_level_at_another_height_comes_in_named_after_the_link() {
    let mut s = Session::new();
    let mut other = Session::new();
    run(&mut other, "level", json!({"name": "Roof deck", "elevation": 9100}));
    run(&mut other, "wall", json!({"points": [[0, 0], [4000, 0]], "level": "Roof deck"}));
    let path = std::env::temp_dir().join(format!("openarchistudio-link-levels-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    run(&mut s, "link", json!({"path": path, "name": "Shell"}));
    let _ = std::fs::remove_file(&path);
    let seen = seen(&s.model);
    let names: Vec<String> = seen.levels().iter().map(|(_, l)| l.name.clone()).collect();
    assert!(names.contains(&"Shell: Roof deck".to_string()), "{names:?}");
    assert_eq!(s.model.levels().len(), 2);
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("openarchistudio-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn plans_draw_a_link_in_halftone_and_never_pick_it() {
    use openarchistudio_core::render::{self, Prim, View};
    let path = architect("plan");
    let mut direct = Session::new();
    run(&mut direct, "open", json!({"path": path}));
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    let view = View { angle: 0.0, scale: 0.08, cx: 4000.0, cy: 3000.0, width: 800, height: 600 };
    let level = s.model.levels()[0].0;
    let own = render::draw(&direct.model, level, view);
    let linked = render::draw(&seen(&s.model), level, view);
    let darkest = |d: &render::Drawing| {
        d.paint_prims()
            .map(|(_, p)| p)
            .map(|p| match p {
                Prim::Fill { color, .. } | Prim::Line { color, .. } => color.0.min(color.1).min(color.2),
                Prim::Image { .. } | Prim::Text { .. } => 255,
            })
            .min()
    };
    assert!(darkest(&own) < Some(60), "a plan's lines are dark");
    assert!(darkest(&linked) > Some(100), "a link is halftone: {:?}", darkest(&linked));
    // The wall stands at (6000, 0): picked in the project's plan, not through the link.
    let at = view.px(P2(6000.0, 0.0));
    assert!(own.pick(at, 4.0).is_some());
    assert_eq!(linked.pick(at, 4.0), None);
    assert!(linked.in_box((0.0, 0.0), (800.0, 600.0), true).is_empty());
}

#[test]
fn the_3d_view_draws_a_link_and_never_picks_it() {
    use openarchistudio_core::graphics::Look;
    use openarchistudio_core::view3d::Scene;
    let path = architect("3d");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    let m = seen(&s.model);
    let scene = Scene::new(&m);
    let cam = scene.fit(30.0, 30.0, 400, 300);
    let image = scene.render_in(&cam, &[], &Look::of_3d(&m));
    let mut drawn = 0;
    for x in (0..400).step_by(5) {
        for y in (0..300).step_by(5) {
            drawn += usize::from(image.color(f64::from(x), f64::from(y)) != openarchistudio_core::render::PAPER);
            assert!(image.pick(f64::from(x), f64::from(y)).is_none_or(|id| !is_linked(id)));
        }
    }
    assert!(drawn > 100, "the walls show: {drawn} pixels");
    assert!(image.shows().iter().all(|id| !is_linked(*id)));
    assert!(image.in_box((0.0, 0.0), (400.0, 300.0), true).iter().all(|id| !is_linked(*id)));
}

#[test]
fn a_link_to_an_ifc_file_is_drawn_too() {
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [5000, 0], [5000, 4000]]}));
    let path = std::env::temp_dir().join(format!("openarchistudio-link-ifc-{}.ifc", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    let mut s = Session::new();
    let made = run(&mut s, "link", json!({"path": path, "at": [100, 200]}));
    let _ = std::fs::remove_file(&path);
    assert!(made["elements"].as_u64().unwrap() > 0, "{made}");
    assert!(!walls(&seen(&s.model)).is_empty());
}

/// A project's links are read side by side when it opens, each file once however many instances read it; one that can't be
/// read is listed by each instance's name and the others load.
#[test]
fn a_projects_links_are_read_side_by_side_when_it_opens() {
    let d = dir("side");
    let (a, b, project) = (d.join("a.arch"), d.join("b.arch"), d.join("project.arch"));
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0]]}));
    run(&mut other, "save", json!({"path": a}));
    run(&mut other, "wall", json!({"points": [[0, 2000], [8000, 2000]]}));
    run(&mut other, "save", json!({"path": b}));
    let mut s = Session::new();
    run(&mut s, "save", json!({"path": project}));
    run(&mut s, "link", json!({"path": "a.arch", "name": "A"}));
    run(&mut s, "link", json!({"path": "a.arch", "name": "A again", "at": [0, 10000]}));
    run(&mut s, "link", json!({"path": "b.arch", "name": "B"}));
    run(&mut s, "save", json!({"path": project}));
    let mut again = Session::new();
    let reply = run(&mut again, "open", json!({"path": project}));
    assert!(reply.get("links_not_loaded").is_none(), "{reply}");
    assert_eq!(walls(&seen(&again.model)).len(), 1 + 1 + 2, "each instance of a, and b");
    std::fs::remove_file(&a).unwrap();
    let mut lost = Session::new();
    let reply = run(&mut lost, "open", json!({"path": project}));
    assert_eq!(
        reply["links_not_loaded"],
        json!([{"name": "A", "error": reply["links_not_loaded"][0]["error"]}, {"name": "A again", "error": reply["links_not_loaded"][1]["error"]}]),
        "{reply}"
    );
    assert_eq!(walls(&seen(&lost.model)).len(), 2, "b loads");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_link_is_kept_by_its_path_and_read_again_when_the_project_opens() {
    let d = dir("file");
    let (arch, project) = (d.join("arch.arch"), d.join("project.arch"));
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0]]}));
    run(&mut other, "save", json!({"path": arch}));
    let mut s = Session::new();
    run(&mut s, "save", json!({"path": project}));
    // A relative path is read from the project's folder, and kept as it was given.
    run(&mut s, "link", json!({"path": "arch.arch", "name": "Arch"}));
    run(&mut s, "save", json!({"path": project}));
    let text = openarchistudio_core::project_file::read_to_string(&project).unwrap();
    assert!(text.contains("arch.arch") && !text.contains("\"loaded\"") && !text.contains("\"Wall\""), "the file holds the path alone");
    let mut again = Session::new();
    let reply = run(&mut again, "open", json!({"path": project}));
    assert!(reply.get("links_not_loaded").is_none(), "{reply}");
    assert_eq!(walls(&seen(&again.model)).len(), 1);
    // The file moves away: the link is there and draws nothing; the project still checks.
    std::fs::remove_file(&arch).unwrap();
    let mut lost = Session::new();
    let reply = run(&mut lost, "open", json!({"path": project}));
    assert_eq!(reply["links_not_loaded"][0]["name"], "Arch", "{reply}");
    assert!(walls(&seen(&lost.model)).is_empty());
    assert_eq!(lost.model.check(), Ok(()));
    // Back again, and read again.
    run(&mut other, "save", json!({"path": arch}));
    let r = run(&mut lost, "reload", json!({}));
    assert_eq!(r["reloaded"], json!(["Arch"]), "{r}");
    assert_eq!(walls(&seen(&lost.model)).len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn reload_reads_a_changed_file_and_only_for_links() {
    let path = architect("reload");
    let mut s = Session::new();
    let id = run(&mut s, "link", json!({"path": path}))["id"].as_u64().unwrap();
    assert_eq!(walls(&seen(&s.model)).len(), 4);
    let mut bigger = Session::new();
    run(&mut bigger, "open", json!({"path": path}));
    run(&mut bigger, "wall", json!({"points": [[0, 0], [0, -3000]]}));
    run(&mut bigger, "save", json!({"path": path}));
    run(&mut s, "reload", json!({"id": id}));
    let _ = std::fs::remove_file(&path);
    assert_eq!(walls(&seen(&s.model)).len(), 5);
    let wall = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id);
    assert_eq!(wall, None);
    let level = s.model.levels()[0].0;
    assert!(s.execute("reload", &json!({"id": level})).unwrap_err().contains("not a link"));
}

#[test]
fn a_link_moves_and_turns_with_the_commands_that_move_and_turn() {
    let path = architect("moved");
    let mut s = Session::new();
    let id = run(&mut s, "link", json!({"path": path}))["id"].as_u64().unwrap();
    let _ = std::fs::remove_file(&path);
    run(&mut s, "move", json!({"ids": [id], "by": [500, 700]}));
    let Some(Element::Link(l)) = s.model.elements.get(id) else { panic!() };
    assert_eq!(l.at, P2(500.0, 700.0));
    run(&mut s, "modify", json!({"id": id, "at": [0, 0], "angle": 180}));
    let corner = walls(&seen(&s.model)).iter().map(|(_, w)| w.start).fold(P2(0.0, 0.0), |a, b| P2(a.0.min(b.0), a.1.min(b.1)));
    assert_eq!((corner.0.round(), corner.1.round()), (-8000.0, -6000.0), "turned half way round");
    run(&mut s, "undo", json!({}));
    run(&mut s, "delete", json!({"ids": [id]}));
    assert!(walls(&seen(&s.model)).is_empty());
    run(&mut s, "undo", json!({}));
    assert_eq!(walls(&seen(&s.model)).len(), 4, "undo brings the link back with what it read");
}

#[test]
fn what_cant_be_a_link_is_refused() {
    let path = architect("refused");
    let mut s = Session::new();
    assert!(s.execute("link", &json!({})).unwrap_err().contains("`path`"));
    assert!(s.execute("link", &json!({"path": "/nowhere/x.arch"})).is_err());
    run(&mut s, "link", json!({"path": path, "name": "A"}));
    assert!(s.execute("link", &json!({"path": path, "name": "A"})).unwrap_err().contains("already named"));
    assert!(s.execute("link", &json!({"path": path, "name": "B", "angle": 1e9})).unwrap_err().contains("angle"));
    assert!(s.execute("link", &json!({"path": path, "name": "C", "at": [1e12, 0]})).is_err());
    let _ = std::fs::remove_file(&path);
    // The project that is itself a link, and the project that is not a project at all.
    assert_eq!(s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Link(_))).count(), 1);
    let junk = std::env::temp_dir().join(format!("openarchistudio-link-junk-{}.arch", std::process::id()));
    std::fs::write(&junk, "not a project").unwrap();
    assert!(s.execute("link", &json!({"path": junk})).is_err());
    let _ = std::fs::remove_file(&junk);
}

#[test]
fn a_linked_project_s_own_links_are_not_followed() {
    let inner = architect("inner");
    let mut mid = Session::new();
    run(&mut mid, "link", json!({"path": inner}));
    let outer_path = std::env::temp_dir().join(format!("openarchistudio-link-mid-{}.arch", std::process::id()));
    run(&mut mid, "save", json!({"path": outer_path}));
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": outer_path}));
    let _ = (std::fs::remove_file(&inner), std::fs::remove_file(&outer_path));
    assert!(walls(&seen(&s.model)).is_empty(), "the link of a link draws nothing");
}

#[test]
fn a_pick_snaps_to_what_a_link_builds() {
    use openarchistudio_core::snap::{self, Kind, Reach, Snaps};
    let path = architect("snap");
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path, "at": [1000, 0]}));
    let _ = std::fs::remove_file(&path);
    let level = s.model.levels()[0].0;
    let reach = Reach { point: 300.0, line: 300.0 };
    // The linked box's corner is at (9000, 0) here: a pick near it lands on it, which the project alone can't do.
    let near = P2(9060.0, 40.0);
    let own = snap::snap(&s.model, level, near, reach, &[], false, &Snaps::default());
    let found = snap::snap(&seen(&s.model), level, near, reach, &[], false, &Snaps::default());
    assert_eq!((own.kind, found.kind), (Kind::Free, Kind::Endpoint), "{own:?} {found:?}");
    assert_eq!(found.at, P2(9000.0, 0.0));
}

#[test]
fn the_render_command_shows_a_link_in_plans_and_in_3d() {
    let path = architect("render");
    let mut bare = Session::new();
    let without = run(&mut bare, "render", json!({"view": "Level 1", "width": 400, "height": 300}));
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    let with = run(&mut s, "render", json!({"view": "Level 1", "width": 400, "height": 300}));
    assert_ne!(with["pngBase64"], without["pngBase64"], "the linked walls are in the picture");
    let three_d = run(&mut s, "render", json!({"view": "3D", "width": 300, "height": 200}));
    let three_d_bare = run(&mut bare, "render", json!({"view": "3D", "width": 300, "height": 200}));
    assert_ne!(three_d["pngBase64"], three_d_bare["pngBase64"]);
}

#[test]
fn a_recovered_project_reads_its_links_from_where_the_project_lives() {
    let (d, elsewhere) = (dir("recover"), dir("backups"));
    let (arch, project, backup) = (d.join("arch.arch"), d.join("project.arch"), elsewhere.join("backup.barch"));
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0]]}));
    run(&mut other, "save", json!({"path": arch}));
    let mut s = Session::new();
    run(&mut s, "save", json!({"path": project}));
    run(&mut s, "link", json!({"path": "arch.arch"}));
    run(&mut s, "autosave", json!({"path": backup}));
    let mut back = Session::new();
    run(&mut back, "recover", json!({"path": backup, "project": project}));
    assert_eq!(walls(&seen(&back.model)).len(), 1, "the backup's folder has no arch.arch; the project's has");
    let _ = (std::fs::remove_dir_all(&d), std::fs::remove_dir_all(&elsewhere));
}

#[test]
fn what_a_link_builds_lies_under_what_the_project_draws() {
    use openarchistudio_core::render::{self, View};
    let path = architect("under");
    let mut s = Session::new();
    run(&mut s, "wall", json!({"points": [[1000, 1000], [7000, 1000]]}));
    run(&mut s, "link", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    let view = View { angle: 0.0, scale: 0.08, cx: 4000.0, cy: 3000.0, width: 800, height: 600 };
    let level = s.model.levels()[0].0;
    let d = render::draw(&seen(&s.model), level, view);
    let first_own = d.owners.iter().position(|o| o.is_some_and(|id| !is_linked(id)));
    let last_linked = d.owners.iter().rposition(|o| o.is_some_and(is_linked));
    assert!(first_own.is_some() && last_linked.is_some());
    assert!(last_linked < first_own, "the link's {last_linked:?} comes before the project's {first_own:?}");
}

#[test]
fn a_link_brings_no_detail_lines_or_regions_into_the_projects_views() {
    use openarchistudio_core::render::{self, View};
    let mut other = Session::new();
    run(&mut other, "wall", json!({"points": [[0, 0], [8000, 0]]}));
    run(&mut other, "detail_line", json!({"points": [[0, 500], [6000, 500]]}));
    let square: Vec<Value> = [[[0, 1000], [3000, 1000]], [[3000, 1000], [3000, 3000]], [[3000, 3000], [0, 3000]], [[0, 3000], [0, 1000]]]
        .into_iter()
        .map(|l| json!(l))
        .collect();
    run(&mut other, "filled_region", json!({"sketch": square, "type": "Masking"}));
    let path = std::env::temp_dir().join(format!("openarchistudio-link-detail-{}.arch", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    run(&mut other, "save", json!({"path": path}));
    let mut s = Session::new();
    run(&mut s, "link", json!({"path": path}));
    let _ = std::fs::remove_file(&path);
    let seen = seen(&s.model);
    let kinds: Vec<&str> = seen.elements.iter().filter(|(id, _)| is_linked(**id)).map(|(_, e)| e.category()).collect();
    assert!(kinds.contains(&"wall"), "its walls come in: {kinds:?}");
    assert!(!kinds.contains(&"line") && !kinds.contains(&"region"), "its annotation stays in it: {kinds:?}");
    // A masking region of the link's would hide this project's wall.
    run(&mut s, "wall", json!({"points": [[500, 1500], [2500, 1500]]}));
    let view = View { angle: 0.0, scale: 0.08, cx: 3000.0, cy: 1500.0, width: 600, height: 400 };
    let level = s.model.levels()[0].0;
    let d = render::draw(&seen, level, view);
    let linked_fills = d
        .prims
        .iter()
        .zip(&d.owners)
        .filter(|(p, o)| matches!(p, render::Prim::Fill { color, .. } if *color == render::PAPER) && o.is_some_and(is_linked))
        .count();
    assert_eq!(linked_fills, 0);
}
