//! Linked models, as Revit's Link Revit: another project's walls, floors, roofs, columns, stairs and the rest of what it
//! builds, drawn in this one's views and taken for a reference. Nothing of it is the project's: the file holds a [`Link`]
//! (a name, a path, where it stands and how far it is turned), a command can't select or edit what it shows, and the
//! schedules, the IFC and the checks never see it.
//!
//! The views draw [`seen`], this project with its links brought in under ids from [`LINKED`] up, so plans, sections, the 3D
//! view and snapping all find a link's elements the way they find the project's own. Each link's level at an elevation this
//! project has a level at stands on that level; the others come in as levels of their own, named after the link.

use crate::commands::Motion;
use crate::commands::transformed;
use crate::geom::P2;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
pub use openarchistudio_drawing::link::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

pub mod manage;

/// How close two levels' elevations must be, mm, for a link's level to stand on this project's.
const SAME_LEVEL: f64 = 1.0;

/// What of a linked project is drawn: what is built. Its views, sheets, schedules and annotation stay in it, and so do its
/// own links and its project's information (an IFC's IfcProject, which has no place in plan: brought, it failed the link).
fn built(e: &Element) -> bool {
    !matches!(
        e,
        Element::Grid(_)
            | Element::ScopeBox(_)
            | Element::Room(_)
            | Element::Dimension(_)
            | Element::Tag(_)
            | Element::Section(_)
            | Element::Elevation(_)
            | Element::Sheet(_)
            | Element::Viewport(_)
            | Element::Text(_)
            | Element::DetailLine(_)
            | Element::FilledRegion(_)
            | Element::DetailGroup(_)
            | Element::RepeatingDetail(_)
            | Element::Spot(_)
            | Element::NorthArrow(_)
            | Element::Schedule(_)
            | Element::View3D(_)
            | Element::PlanView(_)
            | Element::DetailView(_)
            | Element::PanelSchedule(_)
            | Element::RebarDetail(_)
            | Element::ProjectInfo(_)
            | Element::Link(_)
            | Element::Circuit(_)
    )
}

/// The model the views draw: `m`, with what each of its loaded links builds. The model itself where it links nothing.
/// A link that can't be brought in is left out.
pub fn seen(m: &Arc<Model>) -> Arc<Model> {
    made(m).0
}

/// Where each element the views' model brought in comes from: by its id there, the link (this project's element) and its GUID
/// in the linked file.
pub type Origins = BTreeMap<Id, (Id, Guid)>;

/// [`seen`] of `m`, and where what it brought in comes from.
fn made(m: &Arc<Model>) -> (Arc<Model>, Arc<Origins>) {
    if m.loaded.is_empty() {
        return (Arc::clone(m), Arc::default());
    }
    // The links from the lookup, in order of id, rather than from every element: a plan and a dimension ask this.
    let lookup = m.lookup();
    let links: Vec<(Id, &crate::model::Link, &Arc<Model>)> = lookup
        .rare("link")
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Link(l)) => m.loaded.get(&l.path).map(|other| (id, l, other)),
            _ => None,
        })
        .collect();
    if links.is_empty() {
        return (Arc::clone(m), Arc::default());
    }
    let mut out = (**m).clone();
    let mut origins = Origins::new();
    for (id, l, other) in links {
        // ponytail: a link that fails (a file whose parts clash with this project's) is drawn as not there; the status of
        // `reload` says which links are loaded.
        if let Ok(ids) = bring(&mut out, l, other) {
            origins.extend(ids.into_iter().filter_map(|(from, here)| Some((here, (id, other.elements.guid(from)?)))));
        }
    }
    (Arc::new(out), Arc::new(origins))
}

/// What the views draw of a project, kept from one of its models to the next: a model with links brings in every element
/// they build (a tower's IFC links, 170,000 of them, took seconds), so after an edit the one before is brought up to date by
/// what the edit changed, as long as nothing a link stands on changed (a link, a level, the project's information or
/// settings, the loaded files). Then what is derived from the views' model (its lookup, its walls' index, a plan, the 3D scene)
/// follows the edit too, rather than starting again. Shared by the threads that ask.
#[derive(Default)]
pub struct Views {
    /// The project's model, what the views draw of it, and where what that brought in comes from.
    last: std::sync::Mutex<Option<Kept>>,
}

pub type Kept = (Arc<Model>, Arc<Model>, Arc<Origins>);

impl Clone for Views {
    fn clone(&self) -> Views {
        Views { last: std::sync::Mutex::new(self.last.lock().ok().and_then(|l| l.clone())) }
    }
}

impl Views {
    /// [`seen`] of `m`: the one kept, when it is of `m`; else the one kept brought up to date, where it can be; else made.
    pub fn of(&self, m: &Arc<Model>) -> Arc<Model> {
        self.kept(m).1
    }

    /// Element `id` of the views' model of `m` as its link holds it: the link (this project's element) and the element's GUID
    /// in the linked file ([`origin_of`]).
    pub fn origin_of(&self, m: &Arc<Model>, id: Id) -> Option<(Id, Guid)> {
        if !is_linked(id) {
            return None;
        }
        self.kept(m).2.get(&id).copied()
    }

    fn kept(&self, m: &Arc<Model>) -> Kept {
        let kept = self.last.lock().ok().and_then(|l| l.clone());
        if let Some(k) = &kept
            && Arc::ptr_eq(&k.0, m)
        {
            return k.clone();
        }
        let next = match kept.and_then(|(host, was, origins)| Some((patched(&host, &was, m)?, origins))) {
            Some(next) => {
                // Its twin, which tests hold it to: the views' model made from nothing.
                #[cfg(any(test, feature = "oracles"))]
                if crate::oracles::held() {
                    let whole = made(m);
                    let (differ, settings) = whole.0.diff(&next.0);
                    assert_eq!(whole.1, next.1, "where the views' elements come from, brought up to date, differs from made anew");
                    assert!(
                        differ.is_empty() && !settings,
                        "the views' model brought up to date differs from the one made anew at {differ:?}"
                    );
                }
                next
            }
            None => {
                #[cfg(any(test, feature = "oracles"))]
                MADE.with(|n| n.set(n.get() + 1));
                made(m)
            }
        };
        let kept = (Arc::clone(m), next.0, next.1);
        if let Ok(mut last) = self.last.lock() {
            *last = Some(kept.clone());
        }
        kept
    }
}

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// How many times this thread's [`Views`] made the views' model from nothing.
    pub static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The views' model of `m`, from `was`, the one of `before`, by what changed from `before` to `m`: none where only making it
/// again can say (the links, a level, the project's information or any setting changed, a GUID of a link's element taken).
fn patched(before: &Arc<Model>, was: &Arc<Model>, m: &Arc<Model>) -> Option<Arc<Model>> {
    // Nothing was brought in: making it again is as quick.
    if Arc::ptr_eq(before, was) || m.loaded.is_empty() {
        return None;
    }
    let crate::ids::Changed::Ids(ids) = m.changed_since(before) else { return None };
    let bears = |e: &Element| matches!(e, Element::Link(_) | Element::Level(_) | Element::ProjectInfo(_));
    if ids.iter().any(|id| is_linked(*id) || before.elements.get(*id).is_some_and(bears) || m.elements.get(*id).is_some_and(bears)) {
        return None;
    }
    let mut out = (**was).clone();
    for id in ids {
        match (m.elements.get(id), m.elements.guid(id)) {
            (Some(e), Some(g)) => out.elements.insert_as(id, g, e.clone()).ok()?,
            _ => {
                out.elements.remove(id);
            }
        }
    }
    out.next_id = out.next_id.max(m.next_id);
    Some(Arc::new(out))
}

/// A first-level link and the elements it actually contributed to a coordination run.
pub struct Participation {
    pub id: Id,
    pub guid: Guid,
    pub name: String,
    pub path: String,
    pub status: &'static str,
    pub reason: Option<String>,
    pub nested: usize,
}

pub struct Federation {
    pub model: Arc<Model>,
    /// Runtime id -> (index in links, GUID in the source file).
    pub origins: BTreeMap<Id, (usize, Guid)>,
    pub links: Vec<Participation>,
}

/// The view's placement and insertion path, recording outcomes and preserving source GUIDs even
/// when the view had to allocate different ones. Exclusions match a link name or its stored path.
pub fn for_coordination(m: &Arc<Model>, exclude: &[String]) -> Federation {
    let mut out = None;
    let mut origins = BTreeMap::new();
    let mut links = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        let Element::Link(link) = e else { continue };
        let mut part =
            Participation { id, guid, name: link.name.clone(), path: link.path.clone(), status: "missing", reason: None, nested: 0 };
        if exclude.iter().any(|name| name == &link.name || name == &link.path || name == &guid.to_string()) {
            part.status = "excluded";
        } else if link.unloaded {
            part.status = "unloaded";
        } else if let Some(source) = m.loaded.get(&link.path) {
            part.nested = source.elements.values().filter(|e| matches!(e, Element::Link(_))).count();
            let combined = out.get_or_insert_with(|| (**m).clone());
            match bring(combined, link, source) {
                Ok(ids) => {
                    part.status = "included";
                    for (source_id, runtime_id) in ids {
                        if let Some(guid) = source.elements.guid(source_id) {
                            origins.insert(runtime_id, (links.len(), guid));
                        }
                    }
                }
                Err(reason) => {
                    part.status = "failed";
                    part.reason = Some(reason);
                }
            }
        }
        links.push(part);
    }
    Federation { model: out.map_or_else(|| Arc::clone(m), Arc::new), origins, links }
}

/// Resolve host or linked source identities to the IDs of the model drawn in 3D.
pub fn coordination_elements(m: &Arc<Model>, sources: &[(Option<Guid>, Guid)]) -> Vec<Id> {
    if sources.iter().all(|(link, _)| link.is_none()) {
        return sources.iter().filter_map(|(_, source)| m.elements.id(*source)).collect();
    }
    let federation = for_coordination(m, &[]);
    sources
        .iter()
        .filter_map(|&(link, source)| {
            if let Some(link) = link {
                federation.origins.iter().find_map(|(&id, &(idx, guid))| {
                    (guid == source && federation.links.get(idx).is_some_and(|l| l.guid == link)).then_some(id)
                })
            } else {
                m.elements.id(source)
            }
        })
        .collect()
}

/// The link (this project's element) element `id` of the views' [`seen`] model comes from; none for one of the project's own.
pub fn link_of(m: &Arc<Model>, id: Id) -> Option<Id> {
    origin_of(m, id).map(|(link, _)| link)
}

/// What link `l` builds, in `to`: turned and moved as the link says, on `to`'s levels where they stand at the same height.
/// Each element brought in: its id in the link's model, and its id in `to`.
fn bring(to: &mut Model, l: &crate::model::Link, from: &Model) -> Result<BTreeMap<Id, Id>, String> {
    let mut other = from.clone();
    other.elements.retain(|_, e| matches!(e, Element::Level(_)) || built(e));
    let all: BTreeSet<Id> = other.elements.keys().copied().collect();
    // Turned about its origin, then moved to where it stands, and raised.
    let (at, angle, dz) = placement(to, l, from);
    let (sin, cos) = angle.to_radians().sin_cos();
    let map = |p: P2| P2(p.0 * cos - p.1 * sin + at.0, p.0 * sin + p.1 * cos + at.1);
    let motion = Motion { map: &map, slide: None, mirror: false };
    for id in &all {
        if matches!(other.elements.get(*id), Some(Element::Level(_))) {
            continue;
        }
        let e = transformed("link", &other, *id, &motion, &all)?;
        other.elements.insert(*id, e);
    }
    // A level that stands where one of this project's does is that one; another is the link's own.
    let mut matched = BTreeSet::new();
    for id in &all {
        let Some(Element::Level(lv)) = other.elements.get_mut(*id) else { continue };
        lv.elevation += dz;
        let here = to.levels().into_iter().find(|(_, t)| (t.elevation - lv.elevation).abs() < SAME_LEVEL);
        match here {
            Some((_, t)) => {
                lv.name = t.name.clone();
                matched.insert(*id);
            }
            None => lv.name = format!("{}: {}", l.name, lv.name),
        }
    }
    let ask: Vec<Id> = all.difference(&matched).copied().collect();
    if ask.is_empty() {
        return Ok(BTreeMap::new());
    }
    // Library and parameter imports can fail after staging some entries. Keep a failed link out of
    // both the drawn federation and the checked one, including any partially imported resources.
    let mut staged = to.clone();
    let inserted = crate::insert::insert_as(&mut staged, &other, &ask, true, &BTreeSet::new())?;
    *to = staged;
    Ok(inserted.ids)
}

/// Element `id` of the views' [`seen`] model as its link holds it: the link (this project's element) and the element's GUID
/// in the linked file, which never changes and which a dimension measuring to it keeps (`Reference::link`). None for one of
/// the project's own. A file linked twice brings its elements in twice, the second time as copies with GUIDs of their own,
/// so the views' GUID alone can't say which. Makes the views' model: [`Views::origin_of`] keeps it.
pub fn origin_of(m: &Arc<Model>, id: Id) -> Option<(Id, Guid)> {
    if !is_linked(id) {
        return None;
    }
    made(m).1.get(&id).copied()
}
