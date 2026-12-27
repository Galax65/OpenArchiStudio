//! Copy to Clipboard, Cut and Paste, driven through commands as a front end drives them.
mod makemut;

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::model::Element;

fn run(s: &mut Session, cmd: &str, p: Value) -> Value {
    match s.execute(cmd, &p) {
        Ok(v) => v,
        Err(e) => panic!("{cmd} {p}: {e}"),
    }
}

fn err(s: &mut Session, cmd: &str, p: Value) -> String {
    s.execute(cmd, &p).err().unwrap_or_else(|| panic!("{cmd} {p} was accepted"))
}

fn ids(v: &Value) -> Vec<u64> {
    v["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default()
}

/// A box of walls on Level 1 (100000; Level 2 is 100001, 3000 up), and a door in the first.
fn house(s: &mut Session) -> (Vec<u64>, u64) {
    let walls = ids(&run(s, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true})));
    let door = run(s, "door", json!({"at": [2000, 0]}))["id"].as_u64().unwrap_or_default();
    (walls, door)
}

fn walls_on(s: &Session, level: u64) -> Vec<openarchistudio_core::model::Wall> {
    let g = s.model.guid(level);
    s.model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Wall(w) if w.level == g => Some(w.clone()),
            _ => None,
        })
        .collect()
}

fn anchored_wall(s: &mut Session, base: i64) -> u64 {
    ids(&run(s, "wall", json!({"points":[[0,0],[9000,0]],"base_offset":base,"height":7000})))[0]
}

fn anchored_door(s: &mut Session, wall: u64, level: u64, offset: i64) -> u64 {
    run(s, "door", json!({"wall":wall,"offset":1600,"sill_anchor":{"level":level,"offset":offset}}))["id"].as_u64().unwrap()
}

fn placement(s: &Session, id: u64) -> (f64, f64, Option<(u64, f64)>) {
    let m = &s.model;
    let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) else { panic!("no opening {id}") };
    let wall = m.wall(o.host).unwrap();
    let anchor = o.sill_anchor.map(|a| (m.elements.id(a.level).unwrap(), a.offset));
    (o.sill, m.own_base(wall) + o.sill, anchor)
}

#[test]
fn sill_anchor_and_wall_relative_openings_react_differently_to_a_raised_wall() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 2600);
    let door = anchored_door(&mut s, wall, 100000, 0);
    let window = run(&mut s, "window", json!({"wall":wall,"offset":5500,"sill":800}))["id"].as_u64().unwrap();
    assert_eq!(placement(&s, door), (-2600., 0., Some((100000, 0.))));
    run(&mut s, "modify", json!({"id":wall,"base_offset":2900}));
    assert_eq!(placement(&s, door), (-2900., 0., Some((100000, 0.))));
    assert_eq!(placement(&s, window), (800., 3700., None));
    run(&mut s, "undo", json!({}));
    assert_eq!(placement(&s, door), (-2600., 0., Some((100000, 0.))));
    assert_eq!(placement(&s, window), (800., 3400., None));
    run(&mut s, "redo", json!({}));
    assert_eq!(placement(&s, door), (-2900., 0., Some((100000, 0.))));
    run(&mut s, "modify", json!({"id":100000,"elevation":150}));
    assert_eq!(placement(&s, door), (-2900., 150., Some((100000, 0.))));
    assert_eq!(placement(&s, window), (800., 3850., None));
    s.model.check().unwrap();
}

#[test]
fn sill_anchor_manual_edit_updates_the_offset_and_survives_reopening() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 400);
    let window = run(&mut s, "window", json!({"wall":wall,"offset":5000,"sill":2900}))["id"].as_u64().unwrap();
    run(&mut s, "modify", json!({"id":window,"sill_anchor":{"level":"Level 2"}}));
    assert_eq!(placement(&s, window), (2900., 3300., Some((100001, 300.))));
    run(&mut s, "modify", json!({"id":window,"sill":3100}));
    assert_eq!(placement(&s, window), (3100., 3500., Some((100001, 500.))));
    run(&mut s, "undo", json!({}));
    assert_eq!(placement(&s, window), (2900., 3300., Some((100001, 300.))));
    run(&mut s, "redo", json!({}));
    run(&mut s, "modify", json!({"id":100001,"elevation":3300}));
    assert_eq!(placement(&s, window), (3400., 3800., Some((100001, 500.))));
    let path = std::env::temp_dir().join(format!("openarchistudio-sill-{}.arch", openarchistudio_core::ids::Guid::new()));
    run(&mut s, "save", json!({"path":path}));
    let mut opened = Session::new();
    run(&mut opened, "open", json!({"path":path}));
    let _ = std::fs::remove_file(path);
    assert_eq!(placement(&opened, window), placement(&s, window));
    run(&mut opened, "modify", json!({"id":100000,"elevation":100}));
    assert_eq!(placement(&opened, window), (3300., 3800., Some((100001, 500.))));
    run(&mut opened, "modify", json!({"id":100001,"elevation":3450}));
    assert_eq!(placement(&opened, window), (3450., 3950., Some((100001, 500.))));
}

#[test]
fn sill_anchor_detaches_at_the_same_height_when_only_the_datum_is_deleted() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 200);
    let level = run(&mut s, "level", json!({"elevation":4600}))["id"].as_u64().unwrap();
    let door = anchored_door(&mut s, wall, level, -100);
    run(&mut s, "delete", json!({"id":level}));
    assert_eq!(placement(&s, door), (4300., 4500., None));
    run(&mut s, "undo", json!({}));
    assert_eq!(placement(&s, door), (4300., 4500., Some((level, -100.))));
    run(&mut s, "redo", json!({}));
    run(&mut s, "modify", json!({"id":wall,"base_offset":250}));
    assert_eq!(placement(&s, door), (4300., 4550., None));
    run(&mut s, "delete", json!({"id":wall}));
    assert!(!s.model.elements.contains_key(door));
}

#[test]
fn sill_anchor_moves_once_when_the_datum_or_host_is_selected_too() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 300);
    let door = anchored_door(&mut s, wall, 100001, 50);
    run(&mut s, "move", json!({"ids":[door,100001],"by":[0,0,120]}));
    assert_eq!(placement(&s, door), (2870., 3170., Some((100001, 50.))));
    run(&mut s, "move", json!({"ids":[wall,door],"by":[0,0,90]}));
    assert_eq!(placement(&s, door), (2870., 3260., Some((100001, 140.))));
    let copy = run(&mut s, "copy", json!({"ids":[wall],"by":[0,5000,200]}));
    let id = ids(&copy).into_iter().find(|&id| matches!(s.model.elements.get(id), Some(Element::Door(_)))).unwrap();
    assert_eq!(placement(&s, id), (2870., 3460., Some((100001, 340.))));
    assert_eq!(placement(&s, door), (2870., 3260., Some((100001, 140.))));
}

#[test]
fn sill_anchor_paste_maps_the_level_and_refuses_a_missing_datum() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 200);
    let door = anchored_door(&mut s, wall, 100000, 100);
    run(&mut s, "copy_to_clipboard", json!({"ids":[wall,door],"view":100000}));
    let paste = run(&mut s, "paste", json!({"mode":"levels","levels":["Level 2"]}));
    let id = ids(&paste).into_iter().find(|&id| matches!(s.model.elements.get(id), Some(Element::Door(_)))).unwrap();
    assert_eq!(placement(&s, id), (-100., 3100., Some((100001, 100.))));
    run(&mut s, "modify", json!({"id":100001,"elevation":3200}));
    assert_eq!(placement(&s, id), (-100., 3300., Some((100001, 100.))));
    assert_eq!(placement(&s, door), (-100., 100., Some((100000, 100.))));
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 0);
    let door = anchored_door(&mut s, wall, 100001, 0);
    run(&mut s, "copy_to_clipboard", json!({"ids":[wall,door],"view":100000}));
    let paste = run(&mut s, "paste", json!({"mode":"levels","levels":["Level 2"]}));
    assert!(paste["left_out"].to_string().contains("sill reference level"), "{paste}");
    assert_eq!(doors(&s).len(), 1);
}

#[test]
fn sill_anchor_is_remapped_in_a_group_and_follows_an_option_wall() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 500);
    let door = anchored_door(&mut s, wall, 100000, 700);
    run(&mut s, "create_group", json!({"ids":[wall,door]}));
    let group = run(&mut s, "model_group", json!({"type":"Model Group 1","level":"Level 2","at":[0,6000]}));
    let mut made = group["members"].as_array().unwrap().iter().filter_map(Value::as_u64);
    let id = made.find(|&id| matches!(s.model.elements.get(id), Some(Element::Door(_)))).unwrap();
    assert_eq!(placement(&s, id), (200., 3700., Some((100001, 700.))));
    assert_eq!(placement(&s, door), (200., 700., Some((100000, 700.))));
    let mut s = Session::new();
    run(&mut s, "option", json!({"set":"Facade","options":["Brick","Glass"]}));
    run(&mut s, "option", json!({"now":"Facade: Glass"}));
    let wall = anchored_wall(&mut s, 100);
    let door = anchored_door(&mut s, wall, 100001, 100);
    run(&mut s, "option", json!({"now":"Facade: Brick"}));
    run(&mut s, "modify", json!({"id":100001,"elevation":3100}));
    let e = s.model.elements.get(door).unwrap();
    use openarchistudio_core::phasing;
    assert_eq!(phasing::value(&s.model, e, phasing::OPTION), Some("Facade: Glass"));
    assert_eq!(placement(&s, door), (3100., 3200., Some((100001, 100.))));
}

#[test]
fn sill_anchor_modify_changes_the_reference_without_moving_the_selection() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 450);
    let door = anchored_door(&mut s, wall, 100000, 0);
    let window = run(&mut s, "window", json!({"wall":wall,"offset":5500,"sill":800}))["id"].as_u64().unwrap();
    run(&mut s, "modify", json!({"ids":[door,window],"sill_anchor":{"level":"Level 2"}}));
    assert_eq!(placement(&s, door), (-450., 0., Some((100001, -3000.))));
    assert_eq!(placement(&s, window), (800., 1250., Some((100001, -1750.))));
    run(&mut s, "undo", json!({}));
    assert_eq!(placement(&s, door), (-450., 0., Some((100000, 0.))));
    assert_eq!(placement(&s, window), (800., 1250., None));
    run(&mut s, "redo", json!({}));
    run(&mut s, "modify", json!({"id":door,"sill_anchor":{"offset":-2900}}));
    assert_eq!(placement(&s, door), (-350., 100., Some((100001, -2900.))));
    let datum = s.model.guid(100000);
    run(&mut s, "modify", json!({"id":window,"sill_anchor":{"level":datum,"offset":1320}}));
    assert_eq!(placement(&s, window), (870., 1320., Some((100000, 1320.))));
    run(&mut s, "modify", json!({"ids":[door,window],"sill_anchor":null}));
    assert_eq!(placement(&s, door), (-350., 100., None));
    assert_eq!(placement(&s, window), (870., 1320., None));
    run(&mut s, "modify", json!({"id":door,"sill_anchor":{"offset":50.5}}));
    run(&mut s, "modify", json!({"id":wall,"base_offset":500}));
    assert_eq!(placement(&s, door), (50.5, 550.5, None));
    assert_eq!(placement(&s, window), (870., 1370., None));
}

#[test]
fn sill_anchor_modify_rejects_bad_inputs_atomically_and_respects_pinning() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 350);
    let door = anchored_door(&mut s, wall, 100000, 50);
    let start = s.model.to_json().unwrap();
    for datum in [
        json!({}),
        json!(false),
        json!({"level":null}),
        json!({"offset":null}),
        json!({"level":"Absent"}),
        json!({"offset":"no"}),
        json!({"level":100000,"value":10}),
    ] {
        err(&mut s, "modify", json!({"id":door,"sill_anchor":datum}));
    }
    err(&mut s, "modify", json!({"id":door,"sill":50,"sill_anchor":null}));
    err(&mut s, "modify", json!({"id":door,"host":wall,"sill_anchor":null}));
    err(&mut s, "modify", json!({"ids":[door,wall],"sill_anchor":{"level":100001}}));
    assert_eq!(s.model.to_json().unwrap(), start);
    run(&mut s, "pin", json!({"ids":[door]}));
    assert!(err(&mut s, "modify", json!({"id":door,"sill_anchor":null})).contains("pinned"));
    assert!(err(&mut s, "modify", json!({"id":door,"sill":123})).contains("pinned"));
    assert_eq!(placement(&s, door), (-300., 50., Some((100000, 50.))));
}

#[test]
fn sill_anchor_does_not_guess_a_missing_level_or_mask_inconsistent_data() {
    let mut s = Session::new();
    let wall = anchored_wall(&mut s, 450);
    for datum in [json!({"offset":10}), json!({"level":"Absent","offset":10}), json!({"level":100000})] {
        err(&mut s, "door", json!({"wall":wall,"offset":1200,"sill_anchor":datum}));
    }
    err(&mut s, "door", json!({"wall":wall,"offset":1200,"sill":5,"sill_anchor":{"level":100000,"offset":0}}));
    let door = anchored_door(&mut s, wall, 100000, 0);
    let mut inconsistent = (*s.model).clone();
    let Some(Element::Door(o)) = inconsistent.elements.get_mut(door) else { panic!("no door") };
    o.sill += 100.;
    inconsistent.settle_hosts(None);
    assert!(inconsistent.check().unwrap_err().contains("sill"));
}

fn doors(s: &Session) -> Vec<openarchistudio_core::model::Opening> {
    s.model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Door(o) => Some(o.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn walls_pasted_aligned_to_selected_levels_bring_their_doors_and_stand_as_tall_where_no_level_tops_them() {
    let mut s = Session::new();
    let (walls, _) = house(&mut s);
    let copied = run(&mut s, "copy_to_clipboard", json!({"ids": walls, "view": 100000}));
    assert_eq!(copied["count"], 5, "four walls and the door in one: {copied}");
    let pasted = run(&mut s, "paste", json!({"mode": "levels", "levels": ["Level 2"]}));
    assert_eq!(ids(&pasted).len(), 5, "{pasted}");
    let up = walls_on(&s, 100001);
    assert_eq!(up.len(), 4);
    // No level over Level 2: they stand unconnected, 3000 tall, as they were.
    assert!(up.iter().all(|w| w.top_level.is_none() && (w.height - 3000.0).abs() < 1e-6), "{up:?}");
    assert_eq!(up[0].start, openarchistudio_core::geom::P2(0.0, 0.0));
    let marks: Vec<String> = doors(&s).into_iter().map(|o| o.mark).collect();
    assert_eq!(marks.len(), 2);
    assert_ne!(marks[0], marks[1], "a pasted door is marked anew: {marks:?}");
    // One paste is one undo step.
    run(&mut s, "undo", json!({}));
    assert!(walls_on(&s, 100001).is_empty());
}

#[test]
fn a_paste_by_hand_puts_the_middle_of_what_was_copied_where_it_is_clicked() {
    let mut s = Session::new();
    let (walls, _) = house(&mut s);
    run(&mut s, "copy_to_clipboard", json!({"ids": walls, "view": 100000}));
    let pasted = run(&mut s, "paste", json!({"view": 100000, "at": [20000, 3000]}));
    assert_eq!(ids(&pasted).len(), 5);
    let mut xs: Vec<f64> = walls_on(&s, 100000).iter().flat_map(|w| [w.start.0, w.end.0]).collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!((xs.first().copied(), xs.last().copied()), (Some(0.0), Some(24000.0)), "the copy runs 16000 to 24000");
    // Into Level 2's plan by hand: onto Level 2.
    run(&mut s, "paste", json!({"view": 100001, "by": [0, 0]}));
    assert_eq!(walls_on(&s, 100001).len(), 4);
}

#[test]
fn a_door_copied_without_its_wall_is_pasted_into_a_wall_there_or_not_at_all() {
    let mut s = Session::new();
    let (walls, door) = house(&mut s);
    run(&mut s, "copy_to_clipboard", json!({"ids": [door], "view": 100000}));
    let pasted = run(&mut s, "paste", json!({"view": 100000, "by": [3000, 0]}));
    let made = ids(&pasted);
    assert_eq!(made.len(), 1);
    let Some(Element::Door(o)) = s.model.elements.get(made[0]) else { panic!("no door") };
    assert_eq!((o.host, o.offset), (s.model.guid(walls[0]), 5000.0), "in the same wall, 3000 along");
    // Nowhere near a wall: refused, saying why.
    let e = err(&mut s, "paste", json!({"view": 100000, "by": [0, 3000]}));
    assert!(e.contains("no wall"), "{e}");
}

#[test]
fn a_detail_line_goes_to_the_same_place_between_plans_and_by_the_views_own_terms_into_a_section() {
    let mut s = Session::new();
    house(&mut s);
    let line = run(&mut s, "detail_line", json!({"view": 100000, "start": [1000, 1000], "end": [3000, 1000]}))["id"].as_u64().unwrap();
    run(&mut s, "copy_to_clipboard", json!({"ids": [line], "view": 100000}));
    let pasted = run(&mut s, "paste", json!({"mode": "current_view", "view": 100001}));
    let Some(Element::DetailLine(l)) = s.model.elements.get(ids(&pasted)[0]) else { panic!("no line") };
    assert_eq!(l.view, s.model.guid(100001u64));
    assert_eq!(l.curve.points(), vec![openarchistudio_core::geom::P2(1000.0, 1000.0), openarchistudio_core::geom::P2(3000.0, 1000.0)]);
    // A section along x from 0 to 8000 at y 3000: the plan's coordinates as the section's own.
    let sec = run(&mut s, "section", json!({"start": [0, 3000], "end": [8000, 3000]}))["id"].as_u64().unwrap();
    let pasted = run(&mut s, "paste", json!({"mode": "current_view", "view": sec}));
    let Some(Element::DetailLine(l)) = s.model.elements.get(ids(&pasted)[0]) else { panic!("no line") };
    assert_eq!(l.view, s.model.guid(sec));
    assert_eq!(l.curve.points()[0], openarchistudio_core::geom::P2(1000.0, 1000.0));
    // Model elements can't go onto a sheet, nor a plan's line into a 3D view.
    let sheet = run(&mut s, "sheet", json!({}))["id"].as_u64().unwrap();
    let pasted = run(&mut s, "paste", json!({"mode": "current_view", "view": sheet}));
    assert_eq!(ids(&pasted).len(), 1, "a line goes onto a sheet");
}

#[test]
fn a_note_keeps_its_place_on_the_model_between_parallel_sections() {
    let mut s = Session::new();
    house(&mut s);
    let a = run(&mut s, "section", json!({"start": [0, 3000], "end": [8000, 3000]}))["id"].as_u64().unwrap();
    let b = run(&mut s, "section", json!({"start": [2000, 5000], "end": [9000, 5000]}))["id"].as_u64().unwrap();
    let note = run(&mut s, "text", json!({"text": "Lintel", "at": [4000, 2100], "view": a}))["id"].as_u64().unwrap();
    run(&mut s, "copy_to_clipboard", json!({"ids": [note], "view": a}));
    let pasted = run(&mut s, "paste", json!({"mode": "views", "views": [b]}));
    let Some(Element::Text(n)) = s.model.elements.get(ids(&pasted)[0]) else { panic!("no note") };
    assert_eq!((n.view, n.at), (s.model.guid(b), openarchistudio_core::geom::P2(2000.0, 2100.0)), "x 4000 is 2000 along b");
}

#[test]
fn another_project_pastes_the_clipboards_text_with_the_types_it_hasnt() {
    let mut a = Session::new();
    run(&mut a, "type", json!({"category": "wall", "name": "Brick 230", "thickness": 230}));
    let w = ids(&run(&mut a, "wall", json!({"points": [[0, 0], [5000, 0]], "type": "Brick 230"})));
    let text = run(&mut a, "copy_to_clipboard", json!({"ids": w}))["clipboard"].as_str().unwrap_or_default().to_string();
    assert!(openarchistudio_core::clipboard::is_clipboard(&text));
    let mut b = Session::new();
    let pasted = run(&mut b, "paste", json!({"clipboard": text, "mode": "same_place"}));
    let Some(Element::Wall(wall)) = b.model.elements.get(ids(&pasted)[0]) else { panic!("no wall") };
    assert_eq!((wall.type_name.as_str(), wall.level), ("Brick 230", b.model.guid(100000u64)));
    assert!(b.model.types.wall.contains_key("Brick 230"));
}

#[test]
fn cut_takes_them_away_and_paste_puts_them_back() {
    let mut s = Session::new();
    let (walls, _) = house(&mut s);
    let cut = run(&mut s, "cut_to_clipboard", json!({"ids": walls}));
    assert_eq!(cut["count"], 5);
    assert!(walls_on(&s, 100000).is_empty() && doors(&s).is_empty());
    run(&mut s, "paste", json!({"mode": "same_place"}));
    assert_eq!((walls_on(&s, 100000).len(), doors(&s).len()), (4, 1));
}

#[test]
fn a_dimension_without_what_it_measures_and_what_cant_be_copied_are_left_out_saying_why() {
    let mut s = Session::new();
    house(&mut s);
    let e = err(&mut s, "copy_to_clipboard", json!({"ids": [100000]}));
    assert!(e.contains("level"), "{e}");
    let e = err(&mut s, "paste", json!({"mode": "same_place"}));
    assert!(e.contains("empty"), "{e}");
    let e = err(&mut s, "paste", json!({"clipboard": "{\"openarchistudio\": \"clipboard\"}", "mode": "same_place"}));
    assert!(e.contains("no OpenArchiStudio"), "{e}");
    let e = err(
        &mut s,
        "paste",
        json!({"clipboard": "{\"openarchistudio\": \"openarchistudio clipboard\", \"version\": 99, \"source\": {\"project\": 1, \"ids\": []}, \"project\": {}}", "mode": "same_place"}),
    );
    assert!(e.contains("newer"), "{e}");
}

/// The hostile sweep's payloads for `paste` and the copies: a real clipboard of the base's house and its notes, pasted every
/// way, into every kind of view, with places and lists it can't have; and clipboards damaged or of another kind.
pub(crate) fn sweep_payloads(base: &mut Session) -> Vec<(&'static str, Value)> {
    let all: Vec<u64> = base.model.elements.keys().copied().collect();
    let text = base.execute("copy_to_clipboard", &json!({"ids": all, "view": 100000})).map_or(Value::Null, |v| v["clipboard"].clone());
    let s = text.as_str().unwrap_or_default();
    let cut = s.get(..s.len() / 2).unwrap_or_default();
    let mut out = vec![
        ("copy_to_clipboard", json!({"ids": all, "view": "x"})),
        ("cut_to_clipboard", json!({"ids": all})),
        ("cut_to_clipboard", json!({"ids": [100000, 100002]})),
        ("paste", json!({"clipboard": cut, "mode": "same_place"})),
        ("paste", json!({"clipboard": s.replace("openarchistudio clipboard", "x"), "mode": "same_place"})),
        ("paste", json!({"clipboard": 5, "mode": "same_place"})),
        ("paste", json!({"clipboard": text, "mode": "levels", "levels": [100000, "x", 100002, null]})),
        ("paste", json!({"clipboard": text, "mode": "levels", "levels": "Level 1"})),
        ("paste", json!({"clipboard": text, "mode": "views", "views": [100000, 100002, "x"]})),
        ("paste", json!({"clipboard": text, "mode": "picked_level", "level": 100002})),
        ("paste", json!({"clipboard": text, "mode": "manual", "view": 100000, "at": [1e300, 0]})),
        ("paste", json!({"clipboard": text, "mode": "manual", "view": 100000, "by": [f64::MAX, f64::MAX]})),
        ("paste", json!({"clipboard": text, "view": 100000, "at": [5e8, -5e8]})),
        ("paste", json!({"clipboard": text, "mode": "zap"})),
    ];
    for view in base.model.elements.keys().copied().collect::<Vec<_>>() {
        if openarchistudio_core::clipboard::Frame::of(&base.model, view).is_some() {
            out.push(("paste", json!({"clipboard": text, "mode": "current_view", "view": view})));
            out.push(("paste", json!({"clipboard": text, "view": view, "by": [100, 100]})));
            out.push(("paste", json!({"clipboard": text, "mode": "views", "views": [view]})));
        }
    }
    out.push(("paste", json!({"clipboard": text, "mode": "same_place"})));
    out.push(("paste", json!({"clipboard": text, "mode": "levels", "levels": ["Level 1", "Level 2"]})));
    out
}

#[test]
fn what_a_mode_cant_place_is_listed_with_the_reason() {
    let mut s = Session::new();
    let (walls, _) = house(&mut s);
    let line = run(&mut s, "detail_line", json!({"view": 100000, "start": [1000, 1000], "end": [3000, 1000]}))["id"].as_u64().unwrap();
    let mut both = walls.clone();
    both.push(line);
    run(&mut s, "copy_to_clipboard", json!({"ids": both, "view": 100000}));
    // Onto a level: the walls go, the line (which is drawn in a view) is named as left out.
    let pasted = run(&mut s, "paste", json!({"mode": "levels", "levels": ["Level 2"]}));
    let why = pasted["left_out"].to_string();
    assert!(why.contains("drawn in a view"), "{why}");
    // Into a view: the line goes, the walls are named.
    let pasted = run(&mut s, "paste", json!({"mode": "views", "views": [100001]}));
    assert_eq!(ids(&pasted).len(), 1);
    assert!(pasted["left_out"].to_string().contains("model element"), "{pasted}");
}

#[test]
fn a_paste_by_hand_in_a_3d_view_goes_onto_the_level_given_with_its_middle_at_the_point() {
    let mut s = Session::new();
    let (walls, _) = house(&mut s);
    let cam = run(&mut s, "camera", json!({"eye": [-5000, -5000, 1700], "target": [4000, 3000, 1000]}))["id"].as_u64().unwrap_or_default();
    run(&mut s, "copy_to_clipboard", json!({"ids": walls, "view": 100000}));
    let pasted = run(&mut s, "paste", json!({"view": cam, "at": [20000, 3000], "level": "Level 2"}));
    assert_eq!(ids(&pasted).len(), 5, "{pasted}");
    let up = walls_on(&s, 100001);
    assert_eq!(up.len(), 4, "onto Level 2");
    assert!(up.iter().any(|w| w.start == openarchistudio_core::geom::P2(16000.0, 0.0)), "the middle at the point: {up:?}");
    // Without one, on their own levels.
    let pasted = run(&mut s, "paste", json!({"view": cam, "at": [-20000, 3000]}));
    assert_eq!(ids(&pasted).len(), 5, "{pasted}");
    assert_eq!(walls_on(&s, 100000).len(), 8);
    // The default 3D view by its name, made by the paste where nothing has made it yet.
    assert!(s.model.default_3d().is_none());
    let pasted = run(&mut s, "paste", json!({"view": "{3D}", "at": [0, 20000], "level": "Level 1"}));
    assert_eq!(ids(&pasted).len(), 5, "{pasted}");
    assert!(s.model.default_3d().is_some(), "{{3D}} made");
    // A plan's paste is on the plan's level: no `level` beside it.
    let e = err(&mut s, "paste", json!({"view": 100000, "at": [0, 0], "level": "Level 2"}));
    assert!(e.contains("3D"), "{e}");
}

#[test]
fn a_group_is_pasted_as_a_group_of_new_members_even_when_its_members_were_copied_with_it() {
    let mut s = Session::new();
    let walls = ids(&run(&mut s, "wall", json!({"points": [[0, 3000], [0, 0], [4000, 0], [4000, 3000]]})));
    let group = run(&mut s, "create_group", json!({"ids": walls}))["id"].as_u64().unwrap_or_default();
    // The group and its members, as a box round them selects: the members go with the group, not on their own.
    let everything = openarchistudio_core::groups::with_members(&s.model, &[group]);
    assert_eq!(everything.len(), 4);
    let copied = run(&mut s, "copy_to_clipboard", json!({"ids": everything, "view": 100000}));
    assert_eq!(copied["count"], 1, "{copied}");
    let pasted = run(&mut s, "paste", json!({"view": 100000, "by": [10000, 0]}));
    assert_eq!(ids(&pasted).len(), 1, "{pasted}");
    let all = openarchistudio_core::groups::instances(&s.model);
    assert_eq!(all.len(), 2);
    let copy = all.iter().copied().find(|i| *i != group).unwrap_or_default();
    let (old, new) = (openarchistudio_core::groups::members(&s.model, group), openarchistudio_core::groups::members(&s.model, copy));
    assert_eq!((old.len(), new.len()), (3, 3), "each group has members of its own");
    assert!(new.iter().all(|m| !old.contains(m)), "new elements, not the original's");
    assert_eq!(s.model.elements.values().filter(|e| matches!(e, Element::Wall(_))).count(), 6);
}
