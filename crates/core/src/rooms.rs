//! What `rooms` has beside its part in `openarchistudio-model`.

use crate::engine::Session;
use crate::geom::P2;
use crate::model::Ceiling;
use crate::model::Element;
use crate::model::Finish;
use crate::model::Floor;
use crate::model::Guid;
use crate::model::Model;
use crate::model::Part;
use crate::model::Room;
use crate::model::RoomArea;
pub use openarchistudio_exchange::rooms::*;
use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The floors and ceilings of rooms brought up to date with what the command that made the model of `before` changed: made
/// for a room whose type asks for one, given the room's boundary at the walls' faces where that differs, taken out where
/// the type asks for none any more. A project whose room types name no floor and no ceiling pays nothing.
pub(crate) fn follow(s: &mut Session, before: &Model) -> Result<(), String> {
    if !finishes(&s.model) && !finishes(before) {
        return Ok(());
    }
    let levels = dirty_levels(&s.model, before);
    follow_levels(s, levels.as_ref())
}

/// [`follow`] of every level, whatever changed: what a file read needs, and what the tests hold `follow` to.
#[cfg(any(test, feature = "oracles"))]
pub(crate) fn follow_all(s: &mut Session) -> Result<(), String> {
    follow_levels(s, None)
}

fn follow_levels(s: &mut Session, levels: Option<&BTreeSet<Guid>>) -> Result<(), String> {
    let model = Arc::clone(&s.model);
    let m = &*model;
    let levels: Vec<Guid> = match levels {
        Some(l) => l.iter().copied().collect(),
        None => m.levels().into_iter().map(|(id, _)| m.guid(id)).collect(),
    };
    let rooms = Rooms::new(m);
    let mut edits = Vec::new();
    for level in levels {
        for &(id, r) in rooms.placed(level).iter() {
            let rt = m.types.room.get(&r.type_name);
            if rt.is_none_or(|t| !t.finishes()) && r.floor.is_none() && r.ceiling.is_none() {
                continue;
            }
            // Its boundary at the faces, found when a part first asks, once for both.
            let region = OnceCell::new();
            let region = || region.get_or_init(|| rooms.bound(r, RoomArea::Finish).ok().and_then(|g| outline(&g))).as_ref();
            for part in Part::BOTH {
                let want = rt.and_then(|t| t.finish(part));
                let mut link = r.finish(part);
                if let Finish::Connected(g) = link {
                    let is = matches!(
                        (part, m.elements.get(g)),
                        (Part::Floor, Some(Element::Floor(_))) | (Part::Ceiling, Some(Element::Ceiling(_)))
                    );
                    // Deleted, it is let go as Disconnect lets it; a copy of a room names the room's own, and has none yet.
                    let theirs = || {
                        m.lookup()
                            .referrers(&g)
                            .any(|o| o < id && matches!(m.elements.get(o), Some(Element::Room(x)) if x.finish(part) == link))
                    };
                    if !is {
                        link = Finish::Disconnected;
                    } else if theirs() {
                        link = Finish::None;
                    }
                }
                // (A floor or a ceiling made links itself to its room, when it is made.)
                let mut making = false;
                match (link, want) {
                    (Finish::Connected(g), None) => {
                        edits.extend(m.elements.id(g).map(Edit::Remove));
                        link = Finish::None;
                    }
                    (Finish::Disconnected, None) => link = Finish::None,
                    (Finish::None, Some((ty, offset))) => {
                        if let Some((outer, holes)) = region() {
                            edits.push(Edit::Make(id, part, made(r, part, ty, offset, outer.clone(), holes.clone())));
                            making = true;
                        }
                    }
                    (Finish::Connected(g), Some((ty, offset))) => {
                        if let (Some(at), Some(old)) = (m.elements.id(g), m.elements.get(g)) {
                            let new = followed(m, old, r, ty, offset, region());
                            if new != *old {
                                edits.push(Edit::Put(at, new));
                            }
                        }
                    }
                    _ => {}
                }
                if !making && link != r.finish(part) {
                    edits.push(Edit::Link(id, part, link));
                }
            }
        }
    }
    drop(rooms);
    let mut gone = Vec::new();
    for edit in edits {
        let m = s.model_mut();
        match edit {
            Edit::Put(id, e) => {
                m.elements.insert(id, e);
            }
            Edit::Make(room, part, e) => {
                let id = m.insert(e);
                let link = m.elements.guid(id).map_or(Finish::None, Finish::Connected);
                if let Some(Element::Room(r)) = m.elements.get_mut(room) {
                    *r.finish_mut(part) = link;
                }
            }
            Edit::Link(room, part, link) => {
                if let Some(Element::Room(r)) = m.elements.get_mut(room) {
                    *r.finish_mut(part) = link;
                }
            }
            Edit::Remove(id) => gone.push(id),
        }
    }
    if !gone.is_empty() {
        crate::commands::delete_elements(s, &gone)?;
    }
    Ok(())
}

/// Room `r`'s floor or ceiling `old` as the room has it now: on its level, of its type's type and offset, and along
/// `region` when the room is bounded (unbounded, its outline stays as it was). A floor's shape keeps what still lies on it.
fn followed(m: &Model, old: &Element, r: &Room, ty: &str, offset: f64, region: Option<&(Vec<P2>, Vec<Vec<P2>>)>) -> Element {
    match old {
        Element::Floor(f) => {
            let mut new = Floor { type_name: ty.into(), level: r.level, offset, ..f.clone() };
            if let Some((outer, holes)) = region.filter(|(outer, holes)| *outer != f.boundary || *holes != f.openings) {
                new.shape = crate::commands::shape_within(m, f, outer, holes).0;
                (new.boundary, new.openings, new.sketch) = (outer.clone(), holes.clone(), Vec::new());
            }
            Element::Floor(new)
        }
        Element::Ceiling(c) => {
            let mut new = Ceiling { type_name: ty.into(), level: r.level, offset, ..c.clone() };
            if let Some((outer, holes)) = region.filter(|(outer, holes)| *outer != c.boundary || *holes != c.openings) {
                (new.boundary, new.openings, new.sketch) = (outer.clone(), holes.clone(), Vec::new());
            }
            Element::Ceiling(new)
        }
        other => other.clone(),
    }
}
