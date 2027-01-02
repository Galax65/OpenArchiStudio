//! The oracle: random edits of a small tower, each checked by what changed and by the whole model. The engine holds the
//! two checks to the same answer after every command a test runs (`Session::execute`); this drives it through edits
//! no other test makes, valid and not, from a seed, so a failure can be run again.

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::model::{Element, Id, Model};
use openarchistudio_core::sample::tower::{Plate, small_tower};
use openarchistudio_core::testing::random::{Dice, edit, edit_more, frame_some, pick};

#[test]
fn random_edits_of_a_tower_check_the_same_by_what_changed_as_whole() {
    let model = small_tower(1).unwrap();
    for seed in [1u64, 2, 3] {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        // The first command checks the whole tower; from then on, the engine checks what each changes and, here, both.
        frame_some(&mut s);
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ seed);
        let (mut done, mut refused) = (0, 0);
        for _ in 0..60 {
            let (cmd, p) = edit(&mut s, &mut dice);
            match s.execute(&cmd, &p) {
                Ok(_) => done += 1,
                Err(_) => refused += 1,
            }
        }
        assert!(done > 10 && refused > 0, "seed {seed}: {done} done, {refused} refused: the edits should do both");
        assert_eq!(s.model.check(), Ok(()));
        assert!(s.model.elements.values().any(|e| matches!(e, Element::Room(_))));
    }
}

/// A 2D edit of a plan: a detail line, a note, a filled region or a dimension made, moved, copied or taken away, a wall
/// its dimensions measure moved, an edit undone or redone.
fn edit_2d(s: &mut Session, dice: &mut Dice) -> (String, Value) {
    let any = ["line", "text", "region", "dimension"];
    let at = |dice: &mut Dice| [dice.mm(18_000) + 18_000, dice.mm(18_000) + 18_000];
    let by = |dice: &mut Dice| json!([dice.mm(3000), dice.mm(3000)]);
    match dice.below(12) {
        0 => {
            let a = at(dice);
            ("detail_line".into(), json!({"start": a, "end": [a[0] + dice.mm(4000), a[1] + dice.mm(4000)]}))
        }
        1 => ("text".into(), json!({"text": "Note", "at": at(dice)})),
        2 => {
            let [x, y] = at(dice);
            let (w, h) = (dice.mm(2000), dice.mm(2000));
            let c = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            ("filled_region".into(), json!({"sketch": [[c[0], c[1]], [c[1], c[2]], [c[2], c[3]], [c[3], c[0]]]}))
        }
        // Across an office, from wall to wall: one of the long sides' rows.
        3 => {
            let (k, y) = (dice.below(12) as i64, if dice.below(2) == 0 { 2000 } else { 34_000 });
            ("dimension".into(), json!({"refs": [[3000 * k, y], [3000 * k + 3000, y]], "at": [3000 * k + 1500, y - 500]}))
        }
        4 | 5 => ("move".into(), json!({"ids": [pick(s, dice, &any)], "by": by(dice)})),
        6 => ("copy".into(), json!({"ids": [pick(s, dice, &any)], "by": by(dice)})),
        7 => ("delete".into(), json!({"ids": [pick(s, dice, &any)]})),
        // A wall slid along itself or moved across: the dimensions on it follow, or can't, and the edit is refused.
        8 => {
            let wall = pick(s, dice, &["wall"]);
            ("move".into(), json!({"ids": [wall], "by": if dice.below(2) == 0 { json!([dice.mm(500), 0]) } else { by(dice) }}))
        }
        9 => ("undo".into(), json!({})),
        10 => ("redo".into(), json!({})),
        _ => ("delete".into(), json!({"ids": [pick(s, dice, &["wall", "door"])]})),
    }
}

/// Random 2D edits of a tower's annotated plan, each checked by what changed and whole, and its library synced by what
/// changed and whole (the engine holds both to the same answer in tests).
#[test]
fn random_2d_edits_of_an_annotated_plan_check_and_sync_the_same_by_what_changed_as_whole() {
    let model = openarchistudio_core::sample::tower::annotated(Plate::SMALL, 1).unwrap_or_else(|e| panic!("{e}"));
    for seed in [1u64, 2, 3] {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        s.execute("move", &json!({"ids": [], "by": [0, 0]})).ok();
        let mut dice = Dice(0x2d2d_2d2d_1234_5678 ^ seed);
        let (mut done, mut refused) = (0, 0);
        for _ in 0..80 {
            let (cmd, p) = edit_2d(&mut s, &mut dice);
            match s.execute(&cmd, &p) {
                Ok(_) => done += 1,
                Err(_) => refused += 1,
            }
        }
        assert!(done > 30 && refused > 0, "seed {seed}: {done} done, {refused} refused: the edits should do both");
        assert_eq!(s.model.check(), Ok(()));
        assert!(s.model.library_in_step());
    }
}

/// What a point given to a dimension measures to, found among the walls near it, is what every wall, door, window, column
/// and grid of the project would give: at the ends, faces, jambs and corners of a small tower's storey, and between them.
#[test]
fn a_point_finds_the_reference_and_the_end_near_it_that_every_element_would_give() {
    use openarchistudio_core::commands::{endpoint_near, endpoint_near_everywhere, reference_near, reference_near_everywhere};
    use openarchistudio_core::geom::P2;
    let mut s = Session::new();
    s.reset(openarchistudio_core::sample::tower::annotated(Plate::SMALL, 1).unwrap_or_else(|e| panic!("{e}")), None);
    s.execute("grid", &json!({"start": [-2000, 18_050], "end": [38_000, 18_050]})).unwrap();
    // A wall at a sharp angle to another, its mitre running far past its end.
    s.execute("wall", &json!({"points": [[9000, 30_000], [16_000, 30_400]], "height": 4000})).unwrap();
    let m = &s.model;
    let level = m.guid(m.levels()[0].0);
    let mut dice = Dice(0x005e_edd1);
    let mut points = Vec::new();
    for (_, e) in m.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(_) | Element::Door(_))).step_by(3) {
        let near = match e {
            Element::Wall(w) => [w.start, w.end, (w.start + w.end) * 0.5][dice.below(3)],
            Element::Door(o) => m.wall(o.host).map_or(P2(0.0, 0.0), |w| w.start + (w.end - w.start).unit() * o.offset),
            _ => continue,
        };
        points.push(near + P2(dice.mm(400) as f64, dice.mm(400) as f64));
    }
    // Round its columns, one at every grid crossing.
    let columns: Vec<P2> =
        m.elements.values().filter_map(|e| if let Element::StructuralColumn(c) = e { Some(c.at) } else { None }).collect();
    assert!(columns.len() > 10);
    for at in columns.into_iter().step_by(4) {
        points.push(at + P2(dice.mm(400) as f64, dice.mm(400) as f64));
    }
    points.push(P2(9000.0, 18_100.0));
    points.push(P2(16_050.0, 30_380.0));
    assert!(points.len() > 40);
    let (mut found, mut ends, mut on_columns) = (0, 0, 0);
    for p in points {
        let first = reference_near(m, level, p, |_| true);
        assert_eq!(first, reference_near_everywhere(m, level, p, |_| true), "at {p:?}");
        found += usize::from(first.is_some());
        on_columns += usize::from(first.is_some_and(|r| matches!(m.elements.get(r.id), Some(Element::StructuralColumn(_)))));
        // Then one parallel to it, as a dimension's second reference is found.
        if let Some(line) = first.and_then(|r| m.reference_line(&r).ok()) {
            let keep = |l: openarchistudio_core::model::Line| openarchistudio_core::geom::parallel(line.0, line.1, l.0, l.1);
            let q = p + P2(0.0, 3000.0);
            assert_eq!(reference_near(m, level, q, keep), reference_near_everywhere(m, level, q, keep), "at {q:?}");
        }
        let end = endpoint_near(m, level, None, p);
        assert_eq!(end, endpoint_near_everywhere(m, level, None, p), "the end at {p:?}");
        ends += usize::from(end.is_some());
    }
    assert!(found > 20 && ends > 5 && on_columns > 2, "{found} references ({on_columns} on columns) and {ends} ends found");
}

/// The kinds `edit` and `edit_2d` leave out edited at random on a small tower, each command checked by what changed and whole, its library
/// synced both ways, and the plan drawn now and then from the lookup's elements and from every element (the engine and the
/// plan hold both to the same answer in tests).
#[test]
fn random_edits_of_the_other_kinds_check_sync_and_draw_the_same_by_what_changed_as_whole() {
    let model = small_tower(2).unwrap();
    let kinds = std::sync::Mutex::new(std::collections::BTreeSet::new());
    openarchistudio_test_support::at_once([1u64, 2, 3], |seed| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        s.execute("move", &json!({"ids": [], "by": [0, 0]})).ok();
        let level = s.model.levels()[0].0;
        let mut dice = Dice(0x3d3d_7a11_c0de_0188 ^ seed);
        let (mut done, mut refused) = (0, 0);
        for n in 0..70 {
            let (cmd, p) = edit_more(&mut s, &mut dice);
            match s.execute(&cmd, &p) {
                Ok(_) => {
                    done += 1;
                    kinds.lock().unwrap().insert(cmd);
                }
                Err(_) => refused += 1,
            }
            if n % 10 == 9 {
                openarchistudio_core::render::plan(&s.model, level, 800, 600);
            }
        }
        assert!(done > 25 && refused > 0, "seed {seed}: {done} done, {refused} refused: the edits should do both");
        assert_eq!(s.model.check(), Ok(()));
        assert!(s.model.library_in_step());
    });
    let kinds = kinds.into_inner().unwrap();
    for cmd in [
        "dimension_3d",
        "camera",
        "graphic_display_options",
        "work_plane",
        "modify",
        "add_point",
        "roof",
        "schedule",
        "dimension_value",
        "reinforce",
        "symbol_set",
    ] {
        assert!(kinds.contains(cmd), "no `{cmd}` was taken: {kinds:?}");
    }
}

/// The kinds of element the random edits above don't reach: neither in the projects they start from nor made by them. A
/// cache kept from one command to the next ([the plan](../../docs/spatial-core-plan.md), piece 6) is only held to the full
/// computation for the kinds the oracles edit, so a kind named here needs its own oracle before such a cache reads it.
const NOT_EDITED_AT_RANDOM: &[&str] = &[
    "annotation",
    "cable",
    "cadimport",
    "circuit",
    "column",
    "detail",
    "detailgroup",
    "downconductor",
    "duct",
    "elevation",
    "footing",
    "framingsystem",
    "grid",
    "groundconductor",
    "image",
    "link",
    "mass",
    "modelgroup",
    "northarrow",
    "panelschedule",
    "planview",
    "pointcloud",
    "project",
    "propertyline",
    "railing",
    "ramp",
    "rebardetail",
    "refplane",
    "repeatingdetail",
    "roomseparator",
    "scopebox",
    "section",
    "sheet",
    "stair",
    "stripfooting",
    "structuralframing",
    "table",
    "toposolid",
    "viewport",
    "wire",
];

/// Every kind of element is either edited at random by an oracle above or named in [`NOT_EDITED_AT_RANDOM`]: a new kind
/// fails here until whoever adds it decides which, so a cache never reads a kind no oracle holds it to unnoticed.
#[test]
fn every_kind_of_element_is_edited_at_random_or_named_as_not() {
    // serde names every variant when it meets one it doesn't know.
    let e = serde_json::from_value::<Element>(json!({"category": "nothing"})).unwrap_err().to_string();
    let kinds: std::collections::BTreeSet<&str> = e.split('`').skip(3).step_by(2).collect();
    assert!(kinds.len() > 30, "{e}");
    // What the oracles start from, and what their edits make.
    let mut framed = Session::new();
    framed.reset(small_tower(1).unwrap_or_else(|e| panic!("{e}")), None);
    frame_some(&mut framed);
    let annotated = openarchistudio_core::sample::tower::annotated(Plate::SMALL, 1).unwrap_or_else(|e| panic!("{e}"));
    let two = small_tower(2).unwrap_or_else(|e| panic!("{e}"));
    let made = [
        "wall",
        "door",
        "room",
        // By `shell_tool_tests`.
        "shell",
        // By `morph_tests`.
        "morph",
        "line",
        "text",
        "region",
        "dimension",
        "dimension3d",
        "view3d",
        "roof",
        "rebar",
        "spot",
        "component",
        "schedule",
    ];
    let mut edited: std::collections::BTreeSet<String> = made.iter().map(|k| k.to_string()).collect();
    for m in [&framed.model, &annotated, &two] {
        for e in m.elements.values() {
            let v = serde_json::to_value(e).unwrap_or_else(|e| panic!("{e}"));
            edited.extend(v["category"].as_str().map(str::to_string));
        }
    }
    let missing: Vec<&str> = kinds.iter().copied().filter(|k| !edited.contains(*k) && !NOT_EDITED_AT_RANDOM.contains(k)).collect();
    assert!(missing.is_empty(), "no oracle edits these kinds; add them to one, or to NOT_EDITED_AT_RANDOM: {missing:?}");
    let stale: Vec<&&str> = NOT_EDITED_AT_RANDOM.iter().filter(|k| edited.contains(**k) || !kinds.contains(**k)).collect();
    assert!(stale.is_empty(), "these are edited at random now, or are no kind: take them out of NOT_EDITED_AT_RANDOM: {stale:?}");
}

// Give each model its own process deadline. Each still runs both seeds and all four views.
#[test]
fn random_edits_draw_a_plan_again_as_the_whole_plan_draws_one_storey() {
    check_plan_redraw("edit", small_tower(1).unwrap(), edit);
}

#[test]
fn random_edits_draw_a_plan_again_as_the_whole_plan_draws_annotated() {
    let model = openarchistudio_core::sample::tower::annotated(Plate::SMALL, 1).unwrap_or_else(|e| panic!("{e}"));
    check_plan_redraw("edit_2d", model, edit_2d);
}

#[test]
fn random_edits_draw_a_plan_again_as_the_whole_plan_draws_two_storeys() {
    check_plan_redraw("edit_more", small_tower(2).unwrap(), edit_more);
}

/// Random edits of each kind the oracles above make, on a small tower and its annotated plan, each plan drawn again after them from
/// the draw before ([`openarchistudio_core::render::draw_near_kept`]), fitted and zoomed in, floor and ceiling: what is drawn again is held to the
/// whole plan drawn again, primitive for primitive, in the draw itself.
fn check_plan_redraw(name: &str, model: Model, edit: fn(&mut Session, &mut Dice) -> (String, Value)) {
    use openarchistudio_core::render::{View, draw_near_kept, plan_fit};
    openarchistudio_test_support::at_once([1u64, 2], |seed| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        s.execute("move", &json!({"ids": [], "by": [0, 0]})).ok();
        let level = s.model.levels()[0].0;
        let fit = plan_fit(&s.model, level, 800, 600, false);
        let views = [fit, View { scale: fit.scale * 5.0, cx: fit.cx + 4000.0, cy: fit.cy - 3000.0, ..fit }];
        let mut kept: Vec<Option<openarchistudio_core::render::PlanKept>> = (0..4).map(|_| None).collect();
        let mut dice = Dice(0x5eed_a6a1_0000_0001 ^ seed);
        let (mut drawn, mut again) = (0, 0);
        for n in 0..50 {
            let (cmd, p) = edit(&mut s, &mut dice);
            let _ = s.execute(&cmd, &p);
            // Each view now and then, so a draw comes after one edit or several.
            for (k, view) in views.iter().enumerate() {
                for (c, ceiling) in [false, true].into_iter().enumerate() {
                    let slot = k * 2 + c;
                    if (n + slot) % 3 != 0 {
                        continue;
                    }
                    let (_, next) = draw_near_kept(&s.model, level, *view, ceiling, kept[slot].take());
                    drawn += 1;
                    again += usize::from(next.again);
                    kept[slot] = Some(next);
                }
            }
        }
        assert!(again * 3 >= drawn, "{name}, seed {seed}: only {again} of {drawn} plans drawn again");
    });
}

/// Random edits of each kind the oracles above make, on small towers, a section and an elevation of each brought up to date after
/// them from the work before ([`openarchistudio_core::render::SectionWork::update_in_place`]): its solids and points are held to the whole work's in the
/// update itself, and here the picture and the drawing over it to the whole work's, pixel for pixel.
#[test]
fn random_edits_bring_a_section_up_to_date_as_the_whole_section_draws() {
    use openarchistudio_core::render::{
        SectionKept, SectionOverlay, SectionWork, png, section_fit_with, section_picture_kept_cancellable, section_picture_with,
    };
    type Edit = fn(&mut Session, &mut Dice) -> (String, Value);
    let towers = [("edit", small_tower(1).unwrap(), edit as Edit), ("edit_more", small_tower(2).unwrap(), edit_more as Edit)];
    openarchistudio_test_support::at_once(towers.iter().flat_map(|t| [1u64, 2].map(|seed| (t, seed))), |((name, model, edit), seed)| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        let views: Vec<Id> = [
            s.execute("section", &json!({"start": [-2000, 9000], "end": [40_000, 9000]})),
            s.execute("elevation", &json!({"facing": "south"})),
        ]
        .into_iter()
        .map(|r| r.unwrap_or_else(|e| panic!("{e}"))["id"].as_u64().unwrap_or_else(|| panic!("a view's id")))
        .collect();
        let mut before = std::sync::Arc::clone(&s.model);
        let mut work = SectionWork::new_deferred(&before);
        let mut dice = Dice(0x5ec7_10f0_0000_0001 ^ seed);
        let (mut done, mut kept) = (0, 0);
        // Each view framed once, so the picture after an edit can be made from the one before it.
        let framed: Vec<_> = views.iter().map(|id| section_fit_with(&before, &work, *id, 400, 300)).collect();
        let mut pictures: Vec<Option<SectionKept>> = views.iter().map(|_| None).collect();
        let (mut drawn, mut again_drawn) = (0, 0);
        for n in 0..30 {
            let (cmd, p) = edit(&mut s, &mut dice);
            let _ = s.execute(&cmd, &p);
            // Now and then, so an update comes after one edit or several.
            if n % 2 == 1 {
                continue;
            }
            let m = std::sync::Arc::clone(&s.model);
            let again = work.update_in_place(&before, &m, &|| false) == Some(true);
            kept += usize::from(again);
            done += 1;
            if !again {
                work = SectionWork::new_deferred(&m);
            }
            let whole = SectionWork::new(&m);
            for &id in &views {
                let fit = section_fit_with(&m, &whole, id, 400, 300);
                assert_eq!(fit, section_fit_with(&m, &work, id, 400, 300), "{name} {seed} #{n}: the fit");
                let picture = section_picture_with(&m, &work, id, fit, &[]);
                let theirs = section_picture_with(&m, &whole, id, fit, &[]);
                let (Some(picture), Some(theirs)) = (picture, theirs) else { panic!("{name} {seed} #{n}: no picture") };
                if let Err(e) = picture.same_as(&theirs) {
                    panic!("{name} {seed} #{n} after {cmd} {p}: the section's picture isn't the whole work's: {e}");
                }
                let over = png(&SectionOverlay::new(&m, &work, id, fit).draw(&m, Some(&picture)));
                let whole_over = png(&SectionOverlay::new(&m, &whole, id, fit).draw(&m, Some(&theirs)));
                assert!(over == whole_over, "{name} {seed} #{n} after {cmd} {p}: the drawing over the section isn't the whole work's");
            }
            // The picture of each, framed as it was, from the one before the edit: held to the picture made whole in the call.
            for (k, &id) in views.iter().enumerate() {
                let slot = pictures.get_mut(k).unwrap_or_else(|| panic!("a slot"));
                let (picture, next) = section_picture_kept_cancellable(&m, &work, (id, framed[k]), &[], slot.take(), &|| false)
                    .unwrap_or_else(|| panic!("{name} {seed} #{n}: no picture"));
                let theirs = section_picture_with(&m, &whole, id, framed[k], &[]).unwrap_or_else(|| panic!("a picture"));
                if let Err(e) = picture.same_as(&theirs) {
                    panic!("{name} {seed} #{n} after {cmd} {p}: the section's picture from the one before isn't the whole work's: {e}");
                }
                drawn += 1;
                again_drawn += usize::from(next.again());
                *slot = Some(next);
            }
            before = m;
        }
        assert!(kept * 2 >= done, "{name}, seed {seed}: only {kept} of {done} sections brought up to date");
        assert!(again_drawn * 3 >= drawn, "{name}, seed {seed}: only {again_drawn} of {drawn} pictures made from the one before");
    });
}
