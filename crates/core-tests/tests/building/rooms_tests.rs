use openarchistudio_core::engine::Session;
use openarchistudio_core::geom;
use openarchistudio_core::geom::P2;
use openarchistudio_core::geom::Region;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Model;
use openarchistudio_core::model::Room;
use openarchistudio_core::model::RoomArea;
use openarchistudio_core::model::TOL;
use openarchistudio_core::model::Unbound;
use openarchistudio_core::model::region_holds;
use openarchistudio_core::rooms::*;
use serde_json::json;
use std::sync::Arc;

/// A room's boundary as it was always found: among every wall of the project, its level's lines arranged for it alone,
/// and the room that has its space before it among every element.
fn brute(m: &Model, r: &Room, at: RoomArea) -> Result<Region, Unbound> {
    if let Some(k) = &r.kept {
        return k.at(at).cloned().ok_or(Unbound::NotEnclosed);
    }
    if at == RoomArea::Finish {
        let inside = m.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(w) if m.room_bounding(w, r.level))).any(|(id, _)| {
            geom::contains(&openarchistudio_core::walls::outline_filtered(m, *id, None, &|w| m.room_bounding(w, r.level)), r.point)
        });
        if inside {
            return Err(Unbound::NotEnclosed);
        }
    }
    let g = geom::region_at(&m.room_lines_in(r.level, at, None), r.point, TOL).ok_or(Unbound::NotEnclosed)?;
    let me = m.elements.iter().find(|(_, e)| matches!(e, Element::Room(o) if std::ptr::eq(o, r))).map(|(id, _)| *id);
    let before = m
        .elements
        .iter()
        .take_while(|(id, _)| me.is_none_or(|me| **id < me))
        .find(|(_, e)| matches!(e, Element::Room(o) if m.same(o.level, r.level) && region_holds(&g, o.point)))
        .map(|(id, _)| *id);
    before.map_or(Ok(g), |id| Err(Unbound::Shared(id)))
}

/// Every room's boundary, at both measures, as [`Rooms`] finds it and as it was always found.
pub(crate) fn agree(m: &Model) {
    let rooms = Rooms::new(m);
    for (id, e) in &m.elements {
        let Element::Room(r) = e else { continue };
        for at in [RoomArea::Centre, RoomArea::Finish] {
            assert_eq!(rooms.bound(r, at), brute(m, r, at), "room {id} ({}) at {at:?}", r.name);
        }
    }
}

#[test]
fn a_levels_plan_is_found_once_for_each_model_and_again_after_an_edit() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let model = Arc::clone(&s.model);
    let level = model.guid(model.levels()[0].0);
    let a = Rooms::new(&model).plan(level, RoomArea::Finish);
    let b = Rooms::new(&model).plan(level, RoomArea::Finish);
    assert!(Arc::ptr_eq(&a, &b), "a second look at one model finds the plan it found");
    let wall = model.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).expect("a wall");
    s.execute("move", &json!({"ids": [wall], "by": [10.0, 0.0]})).unwrap();
    let c = Rooms::new(&s.model).plan(level, RoomArea::Finish);
    assert!(!Arc::ptr_eq(&a, &c), "an edit's model finds the level's plan again");
    agree(&s.model);
}

#[test]
fn an_edit_lets_go_of_the_plan_its_undo_step_kept() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let level = s.model.guid(s.model.levels()[0].0);
    let a = Rooms::new(&s.model).plan(level, RoomArea::Finish);
    let weak = Arc::downgrade(&a);
    drop(a);
    let wall = s.model.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).expect("a wall");
    s.execute("move", &json!({"ids": [wall], "by": [10.0, 0.0]})).unwrap();
    assert!(weak.upgrade().is_none(), "the model in the undo history lets go of its plan");
    let b = Rooms::new(&s.model).plan(level, RoomArea::Finish);
    let weak = Arc::downgrade(&b);
    drop(b);
    s.execute("undo", &json!({})).unwrap();
    assert!(weak.upgrade().is_none(), "the model a step back leaves lets go of its plan");
}

#[test]
fn a_kept_plan_is_made_again_when_the_same_models_elements_change() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let mut m = (*s.model).clone();
    let level = m.guid(m.levels()[0].0);
    let a = Rooms::new(&m).plan(level, RoomArea::Finish);
    let wall = m.elements.iter().find_map(|(id, e)| matches!(e, Element::Wall(_)).then_some(*id)).expect("a wall");
    if let Some(Element::Wall(w)) = m.elements.get_mut(wall) {
        w.height += 10.0;
    }
    let b = Rooms::new(&m).plan(level, RoomArea::Finish);
    assert!(!Arc::ptr_eq(&a, &b), "the same model's changed elements find the plan again");
    agree(&m);
}

#[test]
fn a_kept_plan_finds_the_rooms_brute_finds() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let level = s.model.guid(s.model.levels()[0].0);
    let _ = Rooms::new(&s.model).plan(level, RoomArea::Finish);
    let _ = Rooms::new(&s.model).plan(level, RoomArea::Centre);
    agree(&s.model);
}

#[test]
fn rooms_found_a_level_at_a_time_are_those_found_one_by_one() {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    agree(&s.model);
    // A room in a wall, at the finish faces; one not enclosed; one on a level of its own.
    s.execute("room_area", &json!({"at": "finish"})).unwrap();
    let m = s.model_mut();
    let level = m.levels()[0].0;
    let level = m.guid(level);
    for point in [(3000.0, 4000.0), (-5000.0, -5000.0), (0.0, 0.0)] {
        m.insert(Element::Room(Room::new(level, P2(point.0, point.1), "Odd", "9")));
    }
    agree(&s.model);
    let tower = openarchistudio_core::sample::tower::small_tower(2).unwrap();
    agree(&tower);
}
