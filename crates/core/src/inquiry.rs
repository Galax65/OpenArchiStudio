//! Revit's Inquiry, and more: elements found by what names them (Select by ID), and what names the elements selected (IDs of
//! Selection). An element is named by its id, its GUID (with or without its dashes and braces, in either case) or its IFC
//! GlobalId (its GUID in 22 characters), any number of them at once, as pasted from a schedule, a clash report or an IFC
//! viewer: separated by spaces, commas, semicolons or lines.

use crate::geom::P2;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
pub use openarchistudio_exchange::inquiry::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// What a list found: the elements, each once, in the order named; the library's entries (types, materials…), which are
/// no elements to select; and what named none.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub ids: Vec<Id>,
    pub library: Vec<Id>,
    pub missing: Vec<String>,
}

/// The elements `text` names; too long a list is cut at [`MAX_LIST`] characters and [`MAX_NAMES`] names.
pub fn find(m: &Model, text: &str) -> Found {
    let mut out = Found::default();
    let mut seen = BTreeSet::new();
    for word in words(text) {
        match (one(m, word), library(m, word)) {
            (Some(id), _) if seen.insert(id) => out.ids.push(id),
            (None, Some(id)) if seen.insert(id) => out.library.push(id),
            (Some(_), _) | (None, Some(_)) => {}
            (None, None) => out.missing.push(word.to_string()),
        }
    }
    out
}

/// The element `word` names: an id, a GUID, or an IFC GlobalId.
pub fn one(m: &Model, word: &str) -> Option<Id> {
    m.elements.id(guid_of(word)?)
}

/// The library entry or part `word` names: its id, its GUID, or that GUID as an IFC GlobalId.
pub fn library(m: &Model, word: &str) -> Option<Id> {
    let g = guid_of(word)?;
    match g.pending() {
        Some(id) => m.library.taken(id).then_some(id),
        None => m.library.by_guid(g).map(|(id, _)| id).or_else(|| m.library.part_by_guid(g).map(|(id, _)| id)),
    }
}

/// What names element `id`: its id, its GUID, its IFC GlobalId; and what it is, its category and what it is called.
#[derive(Debug, Clone, PartialEq)]
pub struct Names {
    pub id: Id,
    pub guid: Guid,
    pub ifc: String,
    /// The element's category, or what the library entry is (`material`, `wall type`).
    pub category: String,
    pub name: String,
}

pub fn names(m: &Model, id: Id) -> Option<Names> {
    if let Some(p) = m.library.part(id) {
        let ifc = crate::ifc::compress(p.guid.as_u128());
        return Some(Names { id, guid: p.guid, ifc, category: p.what.to_string(), name: p.name() });
    }
    if let Some(e) = m.library.get(id) {
        let ifc = crate::ifc::compress(e.guid.as_u128());
        return Some(Names { id, guid: e.guid, ifc, category: e.kind.label(), name: e.name.clone() });
    }
    let e = m.elements.get(id)?;
    let guid = m.elements.guid(id)?;
    let j = crate::element_json(m, id);
    let name = ["name", "variant", "type", "number", "mark", "text"]
        .iter()
        .find_map(|k| j[*k].as_str().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    Some(Names { id, guid, ifc: crate::ifc::compress(guid.as_u128()), category: e.category().to_string(), name: name.to_string() })
}

/// The plan to show elements `ids` in, and the rectangle they take in it, south-west corner then north-east: the plan of the
/// level the first standing on one stands on (a level's own; grids and the rest, the lowest), where they are drawn there.
/// None when the plan draws none of them (sheets, schedules, what its view hides).
pub fn shown(m: &Model, ids: &[Id]) -> Option<(Id, [P2; 2])> {
    let level = selection_level(m, ids)?;
    let d = crate::render::plan(m, level, 2000, 2000);
    let wanted: BTreeSet<Id> = ids.iter().copied().collect();
    let mut bounds = None;
    for (p, owner) in d.prims.iter().zip(&d.owners) {
        if owner.is_some_and(|id| wanted.contains(&id)) {
            for point in p.points() {
                include(&mut bounds, d.view.mm(point));
            }
        }
    }
    Some((level, bounds?))
}

/// The destination level of Show and Zoom to Selection, without drawing it.
pub fn selection_level(m: &Model, ids: &[Id]) -> Option<Id> {
    if ids.is_empty() {
        return None;
    }
    let on = |id: &Id| match m.elements.get(*id)? {
        Element::Level(_) => Some(*id),
        e => m.level_of(e).and_then(|l| m.elements.id(l)),
    };
    ids.iter().find_map(on).or_else(|| m.levels().first().map(|(id, _)| *id))
}

fn include(bounds: &mut Option<[P2; 2]>, q: P2) {
    let [lo, hi] = bounds.get_or_insert([q, q]);
    *lo = P2(lo.0.min(q.0), lo.1.min(q.1));
    *hi = P2(hi.0.max(q.0), hi.1.max(q.1));
}

/// What a complete fitted plan draws, independent of the window's pan and zoom.
/// A selection needs only ownership and extents, never a second retained drawing.
#[derive(Clone)]
pub struct PlanContents {
    ids: Arc<BTreeSet<Id>>,
    bounds: Arc<BTreeMap<Id, Option<[P2; 2]>>>,
}

impl PlanContents {
    /// Use the same fitted floor plan as [`shown`], including labels and crop.
    pub fn draw(m: &Model, level: Id, ceiling: bool) -> Self {
        let d = if ceiling { crate::render::ceiling_plan(m, level, 1600, 1000) } else { crate::render::plan(m, level, 2000, 2000) };
        Self::from_complete(&d)
    }

    /// The caller must supply a whole floor plan, never the portion close
    /// to a zoomed-in camera. Bounds use the actual drawing's transform.
    pub fn from_complete(d: &crate::render::Drawing) -> Self {
        let mut bounds = BTreeMap::new();
        for (p, owner) in d.prims.iter().zip(&d.owners) {
            let Some(id) = *owner else { continue };
            let entry = bounds.entry(id).or_default();
            for point in p.points() {
                include(entry, d.view.mm(point));
            }
        }
        Self { ids: Arc::new(bounds.keys().copied().collect()), bounds: Arc::new(bounds) }
    }

    pub fn ids(&self) -> Arc<BTreeSet<Id>> {
        Arc::clone(&self.ids)
    }

    pub fn bounds(&self, ids: &[Id]) -> Option<[P2; 2]> {
        let mut bounds = None;
        for id in ids {
            if let Some(Some([lo, hi])) = self.bounds.get(id) {
                include(&mut bounds, *lo);
                include(&mut bounds, *hi);
            }
        }
        bounds
    }
}
