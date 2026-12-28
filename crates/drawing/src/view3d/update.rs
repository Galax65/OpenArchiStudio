//! A scene brought up to date after an edit: the triangles of the elements it touched made again, with those of what depends
//! on them, and every other element's kept as they were. [`Scene::new`] stays the whole computation the update is held to.
//!
//! What an element's triangles depend on, besides itself:
//! - what it points at and what points at it (`Element::refs`, `Lookup::referrers`): a door's wall, a wall's doors, a level's
//!   elements, a roof a wall is attached to;
//! - what touches it: a wall's joins, a slab cut by a shaft. Each element made again is compared with what the scene held, and
//!   only one that came out otherwise, or one the edit touched, makes those its box touches (grown a little) be made again, until
//!   none does;
//! - the library (types, materials, objects) and the project's settings: an edit of those is a whole scene again.

use super::Faces;
use super::P3;
use super::Scene;
use super::ShapeKey;
use super::Span;
use super::Tri;
use super::bounds;
use super::corner_normals;
use super::layered;
use super::pattern_frames;
use super::plane_number;
use super::prepare_triangles;
use super::rules_of;
use super::skins_for;
use super::solids_in;
use super::tris::Tris;
use super::whole_model;
use crate::component_geometry::ComponentInstance;
use crate::ids::Changed;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;

/// How far past an element's box another's must lie not to be touched by it, mm: more than a wall's join reaches past its faces.
const REACH: f64 = 10.0;

/// Past this share of the elements made again, the whole scene is made instead.
const MOST: usize = 4;

/// The rounds of making again before the whole scene is made instead: a chain of joins this long is a whole model's.
const ROUNDS: usize = 64;

impl Scene {
    /// The scene of `after`, this being `before`'s, made by what changed between them.
    pub fn update(&self, before: &Model, after: &Model) -> Scene {
        self.update_cancellable(before, after, &|| false).unwrap_or_else(|| Scene::new(after))
    }

    /// A view changing its intersection groups can change untouched solids as well.
    pub fn update_for_look_cancellable(
        &self,
        before: &Model,
        after: &Model,
        look: &crate::graphics::Look,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Scene> {
        if self.fits_joins(look) {
            self.update_cancellable(before, after, cancelled)
        } else {
            Scene::for_look_cancellable(after, look, cancelled)
        }
    }

    /// [`Scene::update`], none when `cancelled`.
    pub fn update_cancellable(&self, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        match self.made_again(before, after, cancelled) {
            Made::Some(made) => self.spliced(after, made, cancelled),
            Made::Whole => Scene::new_among_cancellable(after, None, self.joins, cancelled),
            Made::Cancelled => None,
        }
    }

    /// The elements of `after` whose triangles an edit from `before` changed, each made again.
    pub fn made_again(&self, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Made<Vec<Tri>> {
        // Numbers past a card's planes and copies would need the whole scene numbered again.
        if self.table.next > u32::MAX as usize / 4 {
            return Made::Whole;
        }
        made_again(self, before, after, cancelled)
    }

    /// This scene with `made`'s elements' triangles in place of theirs, and every element of `after` that isn't any more taken
    /// out.
    fn spliced(&self, after: &Model, mut made: HashMap<Id, Vec<Tri>>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
        let mut skins = self.skins.clone();
        for own in made.values() {
            skins_for(after, &mut skins, own);
        }
        let rules = rules_of(after, made.keys().copied());
        let mut table = self.table.clone();
        let n = self.tris.len() + made.values().map(Vec::len).sum::<usize>();
        let mut out = Parts {
            tris: Tris::default(),
            planes: Vec::with_capacity(n),
            smooth: Vec::with_capacity(n),
            faces: Faces(Vec::with_capacity(n)),
            placements: Vec::with_capacity(self.placements.len()),
            spans: Vec::with_capacity(self.spans.len()),
        };
        let mut keys = self.shape_keys.clone();
        let mut shapes = self.shapes.clone();
        let mut shared = self.shared.clone();
        for (n, (id, e)) in after.elements.iter().enumerate() {
            if n % 4096 == 0 && cancelled() {
                return None;
            }
            let start = out.tris.len();
            if let Some(own) = made.remove(id) {
                let faces: Vec<&'static str> = own.iter().map(|t| rules.get(&t.owner).map_or("", |r| r.face(&t.p))).collect();
                out.smooth.extend(corner_normals(&own).into_iter().map(|n| shared.normals(n)));
                let automatic = super::construction(after, *id);
                out.planes.extend(own.iter().map(|t| plane_number(table.assign_face(t, automatic))));
                out.faces.extend(faces);
                let copies = copies_in(after, *id, e, &own, &mut keys, &mut shapes);
                // Its copies held once, as a whole scene holds them.
                let len = own.len();
                out.tris.extend_from(&Tris::compact(own, &copies, &shapes, &mut shared), 0..len);
                out.placements.extend(copies.into_iter().map(|(first, copy)| (start + first, copy)));
            } else if let Some(span) = self.span(*id) {
                let at = span.at.clone();
                out.tris.extend_from(&self.tris, at.clone());
                out.planes.extend_from_slice(self.planes.get(at.clone())?);
                out.smooth.extend_from_slice(self.smooth.get(at.clone())?);
                out.faces.extend_codes(self.faces.codes(at.clone())?);
                // In the scene's order, so an element's copies are together however many it has.
                let from = self.placements.partition_point(|(first, _)| *first < at.start);
                for (first, copy) in self.placements.get(from..).unwrap_or_default().iter().take_while(|(first, _)| *first < at.end) {
                    out.placements.push((first - at.start + start, *copy));
                }
                out.spans.push(Span { id: *id, at: start..out.tris.len(), bounds: span.bounds });
                continue;
            }
            let end = out.tris.len();
            if end > start {
                let bounds = bounds(out.tris.get(start..end).unwrap_or_default().iter().flat_map(|t| t.p)).unwrap_or_default();
                out.spans.push(Span { id: *id, at: start..end, bounds });
            }
        }
        out.tris.shrink_to_fit();
        let (masses, levels, scans) = whole_model(after, &out.spans);
        let mappings = super::mapping::Maps::for_scene(after, &out.spans, &out.tris, &skins, cancelled)?;
        Some(Scene {
            joins: self.joins,
            tris: out.tris,
            planes: out.planes,
            smooth: out.smooth,
            faces: Arc::new(out.faces),
            shared,
            skins,
            frames: pattern_frames(after),
            mappings,
            edges: std::sync::OnceLock::new(),
            near: std::sync::OnceLock::new(),
            masses,
            levels,
            boxes: super::scope_boxes(after),
            scans,
            placements: out.placements,
            shapes,
            shape_keys: keys,
            spans: out.spans,
            table,
        })
    }

    /// Where element `id`'s triangles are.
    pub fn span(&self, id: Id) -> Option<&Span> {
        let k = self.spans.binary_search_by_key(&id, |s| s.id).ok()?;
        self.spans.get(k)
    }
}

/// What a view keeps of each element, made of the model and brought up to date by [`made_again`]: a scene's triangles, a
/// section's solids.
pub trait Kept {
    fn joins(&self) -> u32 {
        0
    }
    /// What it holds of one element.
    type Of: Default;
    /// Where what it holds of `id` is, if anything.
    fn bounds(&self, id: Id) -> Option<[P3; 2]>;
    /// The elements it holds something of that touch one of `boxes`.
    fn touching(&self, boxes: &[[P3; 2]]) -> BTreeSet<Id>;
    /// The elements of `after` that it holds nothing of though they could have something: what touches one may give it some.
    fn empty(&self, after: &Model) -> Vec<Id> {
        after.elements.iter().filter(|(id, e)| draws(e) && self.bounds(**id).is_none()).map(|(id, _)| *id).collect()
    }
    /// What it would hold of `elements`, of `m`, each as the whole computation makes it.
    fn make(&self, m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Self::Of>;
    /// Whether `made` (none: nothing) isn't what it holds of `id`.
    fn differs(&self, id: Id, made: Option<&Self::Of>) -> bool;
    /// Where `made` is.
    fn bounds_of(made: &Self::Of) -> Option<[P3; 2]>;
}

/// The elements of `after` an edit from `before` reaches in what `kept` holds, each made again: what the edit touched, with what
/// points at it and what it points at, and what touches (grown by [`REACH`]) one that came out otherwise, until none does.
pub fn made_again<K: Kept>(kept: &K, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Made<K::Of> {
    let Changed::Ids(changed) = after.changed_since(before) else { return Made::Whole };
    let (old, new) = (before.lookup(), after.lookup());
    // The walls' and runs' index kept with the model, brought up to date from the one before by what changed.
    let mut index = after.wall_index();
    if kept.joins() != 0 {
        index = std::sync::Arc::new((*index).clone().for_layers(kept.joins()));
    }
    let thickest =
        [before, after].iter().flat_map(|m| m.types.wall.values().map(|t| t.thickness)).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // What it holds nothing of yet that could have something: what touches it may give it some.
    let empty = kept.empty(after);
    let mut made: HashMap<Id, K::Of> = HashMap::new();
    // What is to be made next: what the edit touched, then what touches what came out otherwise.
    let mut pending: BTreeSet<Id> = changed.clone();
    // What came out otherwise in the round before, whose pointers either way are made in this one.
    let mut moved: Vec<Id> = Vec::new();
    for _ in 0..ROUNDS {
        if pending.is_empty() && moved.is_empty() {
            return Made::Some(made);
        }
        if cancelled() {
            return Made::Cancelled;
        }
        // With what points at it, either way.
        let mut wanted: BTreeSet<Id> = BTreeSet::new();
        wanted.extend(pending.iter().copied());
        for &id in pending.iter().chain(&moved) {
            for (m, lookup) in [(before, &old), (after, &new)] {
                let Some(e) = m.elements.get(id) else { continue };
                if let Some(g) = m.elements.guid(id) {
                    wanted.extend(lookup.referrers(&g));
                    // A hidden operator can move outside the old extent and still
                    // change its targets. Follow links even when boxes do not meet.
                    for (target, links) in m.solid_operations.iter() {
                        if links.iter().any(|op| op.operator == g)
                            && let Some(t) = m.elements.id(*target)
                        {
                            wanted.insert(t);
                        }
                    }
                }
                wanted.extend(e.refs().iter().filter_map(|g| after.elements.id(*g)));
            }
        }
        let fresh: Vec<(Id, &Element)> =
            wanted.iter().filter(|id| !made.contains_key(id)).filter_map(|id| Some((*id, after.elements.get(*id)?))).collect();
        if (made.len() + fresh.len()) * MOST > after.elements.len().max(1) {
            return Made::Whole;
        }
        let mut own = kept.make(after, &fresh, &index);
        // Where what came out otherwise was and is: what the edit touched (gone, too) and what was made unlike before.
        let mut regions: Vec<[P3; 2]> = Vec::new();
        moved = Vec::new();
        for id in wanted.iter().filter(|id| !made.contains_key(id)) {
            let now = own.get(id);
            if changed.contains(id) || kept.differs(*id, now) {
                regions.extend(kept.bounds(*id));
                regions.extend(now.and_then(K::bounds_of));
                regions.extend(shaft_reach(before, *id));
                regions.extend(shaft_reach(after, *id));
                moved.push(*id);
            }
        }
        // Gone, it was made as nothing.
        for id in &wanted {
            if !made.contains_key(id) {
                made.insert(*id, own.remove(id).unwrap_or_default());
            }
        }
        let grown: Vec<[P3; 2]> = regions.iter().map(|[lo, hi]| [lo.map(|v| v - REACH), hi.map(|v| v + REACH)]).collect();
        pending = kept.touching(&grown);
        // A wall joins another whose location line comes within the thickest wall's thickness of its end, which its own
        // box, cut back at a join, may be farther from.
        let near: Vec<([f64; 4], f64, f64)> = regions.iter().map(|[lo, hi]| ([lo[0], lo[1], hi[0], hi[1]], lo[2], hi[2])).collect();
        if !near.is_empty() {
            pending.extend(old.walls_near_at(&near, thickest + REACH));
            pending.extend(new.walls_near_at(&near, thickest + REACH));
        }
        if !grown.is_empty() {
            pending.extend(empty.iter().copied());
        }
        pending.retain(|id| !made.contains_key(id));
    }
    Made::Whole
}

impl Kept for Scene {
    fn joins(&self) -> u32 {
        self.joins
    }
    type Of = Vec<Tri>;
    fn bounds(&self, id: Id) -> Option<[P3; 2]> {
        self.span(id).map(|s| s.bounds)
    }
    fn touching(&self, boxes: &[[P3; 2]]) -> BTreeSet<Id> {
        let reach = Reach::of(boxes);
        self.spans.iter().filter(|s| reach.touches(&s.bounds)).map(|s| s.id).collect()
    }
    fn make(&self, m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Vec<Tri>> {
        element_tris(m, elements, index)
    }
    fn differs(&self, id: Id, made: Option<&Vec<Tri>>) -> bool {
        let was = self.span(id).and_then(|s| self.tris.get(s.at.clone())).unwrap_or_default();
        was != made.map(Vec::as_slice).unwrap_or_default()
    }
    fn bounds_of(made: &Vec<Tri>) -> Option<[P3; 2]> {
        bounds(made.iter().flat_map(|t| t.p))
    }
}

/// Boxes, in a coarse grid of cells, so whether a box touches one of them asks only those in the cells it is in.
pub struct Reach<'a> {
    boxes: &'a [[P3; 2]],
    cells: HashMap<[i64; 3], Vec<usize>>,
    /// Those over too many cells to list in each: asked of every box.
    everywhere: Vec<usize>,
}

impl<'a> Reach<'a> {
    /// A cell's side, mm: a storey.
    const CELL: f64 = 4000.0;
    /// The most cells a box is listed in.
    const MOST: i64 = 4096;

    /// The cells a box is in, or none where they are too many (or it isn't finite).
    pub(crate) fn cells([lo, hi]: &[P3; 2]) -> Option<[std::ops::RangeInclusive<i64>; 3]> {
        let at = |v: f64| (v / Self::CELL).floor();
        let (a, b) = (lo.map(at), hi.map(at));
        if !a.iter().chain(&b).all(|v| v.is_finite() && v.abs() < 1e12) {
            return None;
        }
        let (a, b) = (a.map(|v| v as i64), b.map(|v| v as i64));
        let count = (0..3).try_fold(1i64, |n, k| n.checked_mul(b[k] - a[k] + 1))?;
        (count <= Self::MOST).then(|| std::array::from_fn(|k| a[k]..=b[k]))
    }

    fn of(boxes: &'a [[P3; 2]]) -> Reach<'a> {
        let mut out = Reach { boxes, cells: HashMap::new(), everywhere: Vec::new() };
        for (n, b) in boxes.iter().enumerate() {
            match Self::cells(b) {
                Some([xs, ys, zs]) => {
                    for x in xs {
                        for y in ys.clone() {
                            for z in zs.clone() {
                                out.cells.entry([x, y, z]).or_default().push(n);
                            }
                        }
                    }
                }
                None => out.everywhere.push(n),
            }
        }
        out
    }

    /// Whether `b` touches one of the boxes.
    fn touches(&self, b: &[P3; 2]) -> bool {
        let meets = |n: &usize| self.boxes.get(*n).is_some_and(|g| (0..3).all(|k| b[0][k] <= g[1][k] && g[0][k] <= b[1][k]));
        if self.everywhere.iter().any(meets) {
            return true;
        }
        match Self::cells(b) {
            Some([xs, ys, zs]) => xs
                .into_iter()
                .any(|x| ys.clone().any(|y| zs.clone().any(|z| self.cells.get(&[x, y, z]).is_some_and(|ns| ns.iter().any(meets))))),
            None => self.boxes.iter().enumerate().any(|(n, _)| meets(&n)),
        }
    }
}

/// What making again found.
pub enum Made<T> {
    Some(HashMap<Id, T>),
    Whole,
    Cancelled,
}

/// A scene's lists, gathered element by element.
#[derive(Default)]
struct Parts {
    tris: Tris,
    planes: Vec<u32>,
    smooth: Vec<Option<Arc<[P3; 3]>>>,
    faces: Faces,
    placements: Vec<(usize, ComponentInstance)>,
    spans: Vec<Span>,
}

/// Whether the scene makes triangles of an element of this kind.
pub fn draws(e: &Element) -> bool {
    e.run().is_some()
        || matches!(
            e,
            Element::Wall(_)
                | Element::Floor(_)
                | Element::Ceiling(_)
                | Element::Roof(_)
                | Element::Column(_)
                | Element::StructuralColumn(_)
                | Element::Footing(_)
                | Element::FramingMember(_)
                | Element::FramingSystem(_)
                | Element::Rebar(_)
                | Element::Mass(_)
                | Element::Toposolid(_)
                | Element::Shell(_)
                | Element::Morph(_)
                | Element::Component(_)
                | Element::Stair(_)
                | Element::Ramp(_)
                | Element::Railing(_)
                | Element::Door(_)
                | Element::Window(_)
        )
}

/// Where shaft `id` cuts, in `m`: its plan box over its span.
fn shaft_reach(m: &Model, id: Id) -> Option<[P3; 2]> {
    if !matches!(m.elements.get(id), Some(e) if e.category() == "shaft") {
        return None;
    }
    let shafts = m.derived.shafts(&m.elements, || m.shaft_table());
    let s = shafts.iter().find(|s| s.id == id)?;
    Some([[s.plan[0], s.plan[1], s.bottom], [s.plan[2], s.plan[3], s.top]])
}

/// The triangles of `elements`, each element's as the whole scene makes them: painted, its curves numbered its own.
fn element_tris(m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Vec<Tri>> {
    let made = |chunk: &[(Id, &Element)]| {
        let mut tris = Vec::new();
        for solid in solids_in(m, chunk, Some(index)).into_iter().flat_map(|s| layered(m, s)) {
            solid.tris(&mut tris);
        }
        tris
    };
    // Many, on the render threads as the whole scene makes them.
    let tris: Vec<Tri> = match (elements.len() >= 1000).then(super::render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(128).map(made).collect::<Vec<_>>()).into_iter().flatten().collect()
        }
        None => made(elements),
    };
    let rules = rules_of(m, elements.iter().map(|(id, _)| *id));
    let mut out: HashMap<Id, Vec<Tri>> = HashMap::new();
    for t in tris {
        out.entry(t.owner).or_default().push(t);
    }
    for (&id, own) in &mut out {
        prepare_triangles(m, &rules, id, own);
    }
    out
}

/// The copies of shapes element `id` is, as the whole scene finds them, each with where it starts among the element's
/// triangles: a component's of its object's, a round run's of its material's tube, a curtain wall's parts; a shape one is the
/// first of is added.
fn copies_of(
    m: &Model,
    id: Id,
    e: &Element,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, ComponentInstance)> {
    if m.solid_target(id) {
        return Vec::new();
    }
    if let Element::Wall(w) = e {
        return if crate::curtain::pattern(m, w).is_some() { super::curtain_copies(m, id, w, keys, shapes) } else { Vec::new() };
    }
    copy_of(m, id, e, keys, shapes).map(|copy| (0, copy)).into_iter().collect()
}

/// The one copy a component or a round run is.
fn copy_of(
    m: &Model,
    id: Id,
    e: &Element,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Option<ComponentInstance> {
    match e {
        Element::Component(c) => {
            let key = ShapeKey::Object(crate::component_geometry::SharedComponents::key(m, c));
            let shape = match keys.get(&key) {
                Some(n) => *n,
                None => {
                    shapes.push(m.component_local_pieces(c).iter().flat_map(|p| p.tris.iter().copied()).collect());
                    keys.insert(key, shapes.len() - 1);
                    shapes.len() - 1
                }
            };
            Some(ComponentInstance::placed(id, shape, &m.component_placement(c)))
        }
        _ => {
            let (t, g) = (m.run_type(e)?, m.run_geom(e)?);
            if !g.round || t.profile.is_some() {
                return None;
            }
            let key = ShapeKey::Tube(t.material.clone());
            let shape = match keys.get(&key) {
                Some(n) => *n,
                None => {
                    shapes.push(crate::runs::unit_tube().0);
                    keys.insert(key, shapes.len() - 1);
                    shapes.len() - 1
                }
            };
            Some(g.tube_place(id, shape)).filter(ComponentInstance::solid)
        }
    }
}

/// The copies of shapes element `id`'s triangles `own` are, to the last bit ([`copies_of`]), each with where it starts among
/// them.
pub(super) fn copies_in(
    m: &Model,
    id: Id,
    e: &Element,
    own: &[Tri],
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, ComponentInstance)> {
    let mut out = Vec::new();
    for (first, copy) in copies_of(m, id, e, keys, shapes) {
        let len = shapes.get(copy.shape).map_or(0, Vec::len);
        if let (Some(local), Some(made)) = (shapes.get(copy.shape), own.get(first..first + len))
            && placed(local, &copy, made)
        {
            out.push((first, copy));
        }
    }
    out
}

/// Whether `own` is `local` placed by `copy`, to the last bit.
pub(super) fn placed(local: &[[P3; 3]], copy: &ComponentInstance, own: &[Tri]) -> bool {
    !local.is_empty() && local.len() == own.len() && local.iter().zip(own).all(|(l, t)| l.map(|q| copy.place(q)) == t.p)
}
