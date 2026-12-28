//! What each edit of a project reaches, as far as its schedules read, a step for each edit: a schedule however many edits
//! behind asks what the steps since reached, and every other row of it still stands ([`super::rows`]). The steps are shared by
//! the model's copies, so an undo is one more edit.
//!
//! Each field says what it reads ([`reads`]); **one not known to read less reads everything**, and any edit of something built
//! makes every row again: slow, never wrong. So does a setting of the project changed: a type, a material, an object, a unit.

use super::From;
use super::MULTI;
use super::own;
use crate::model::Element;
use crate::model::Id;
use crate::model::Level;
use crate::model::Model;
use crate::view3d::Kept;
use crate::view3d::MadeAgain;
use crate::view3d::P3;
use crate::view3d::Reach;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::hash::Hash;
use std::hash::Hasher;

/// What a row reads beside its element, what that points at and what points at that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Reads {
    /// The rooms round it.
    pub rooms: bool,
    /// Its solid: what touches it, joins it and cuts it.
    pub solids: bool,
    /// Anything built.
    pub built: bool,
    /// Anything at all: what is drawn and placed on sheets too.
    pub all: bool,
}

impl Reads {
    const NEAR: Reads = Reads { rooms: false, solids: false, built: false, all: false };
    const ROOMS: Reads = Reads { rooms: true, ..Reads::NEAR };
    const SOLIDS: Reads = Reads { solids: true, ..Reads::NEAR };
    pub(super) const BUILT: Reads = Reads { built: true, ..Reads::NEAR };
    const ALL: Reads = Reads { all: true, ..Reads::BUILT };

    fn and(self, o: Reads) -> Reads {
        Reads { rooms: self.rooms || o.rooms, solids: self.solids || o.solids, built: self.built || o.built, all: self.all || o.all }
    }
}

/// Kinds that nothing built is worked out from: views, what is drawn in them, and the sheets' contents.
const DRAWN: &[&str] = &[
    "annotation",
    "detail",
    "dimension",
    "dimension3d",
    "elevation",
    "image",
    "line",
    "northarrow",
    "panelschedule",
    "planview",
    "rebardetail",
    "region",
    "repeatingdetail",
    "schedule",
    "section",
    "sheet",
    "spot",
    "spotcoordinate",
    "table",
    "tag",
    "text",
    "view3d",
    "viewport",
];

/// Kinds whose rows are each one element's, and kept so. A row of any other is worked out from more, or its element is one of few.
const EACH: &[&str] = &[
    "beam",
    "buildingmaterial",
    "cable",
    "cabletray",
    "ceiling",
    "column",
    "component",
    "conduit",
    "door",
    "downconductor",
    "duct",
    "finish",
    "floor",
    "footing",
    "groundconductor",
    "inventory",
    "morph",
    "opening",
    "pipe",
    "region",
    "roof",
    "shell",
    "stripfooting",
    "structuralcolumn",
    "toposolid",
    "wall",
    "window",
    "wire",
];

/// What the fields `names` of a schedule of `cat` read, of the categories `listed` for a multi-category one.
pub(super) fn reads<'a>(cat: &str, listed: &[String], names: impl Iterator<Item = &'a str>) -> Reads {
    let names: BTreeSet<&str> = names.collect();
    let of = |cat: &str| match cat {
        // A sheet's scale is its viewports', and a level's rows are few.
        "sheet" | "level" => Reads::ALL,
        // Every finish and every layer is measured.
        "finish" | "buildingmaterial" => Reads::SOLIDS,
        _ if !EACH.contains(&cat) => Reads::BUILT,
        _ => names.iter().map(|n| field(cat, n)).fold(Reads::NEAR, Reads::and),
    };
    if cat == MULTI { listed.iter().map(|c| of(c)).fold(Reads::NEAR, Reads::and) } else { of(cat) }
}

/// What field `name` of an element of `cat` reads.
fn field(cat: &str, name: &str) -> Reads {
    if cat == "region" {
        return Reads::NEAR;
    }
    let found = |cat: &str| own(cat).1.iter().find(|(n, _, _)| *n == name).map(|(_, _, from)| *from);
    match found(cat).or_else(|| found(MULTI)) {
        // A project parameter's value is its element's, or its type's; an object's is worked out from its own parameters.
        None => Reads::NEAR,
        Some(From::Level | From::Count | From::Param | From::Category | From::Material | From::Operation | From::Handing) => Reads::NEAR,
        Some(From::Nominal(_) | From::ObjectArea(_) | From::Flag(_)) => Reads::NEAR,
        Some(From::Ref("host" | "host_element" | "supply_from")) => Reads::NEAR,
        Some(From::Faces) => Reads::SOLIDS,
        Some(From::Inventory(_, "category" | "mark" | "material")) => Reads::NEAR,
        // An attached wall's height is what it stands under.
        Some(From::Inventory(..)) => Reads::SOLIDS,
        // As its own category has it; a wall's and an opening's area with none of its own is their sizes'.
        Some(From::Shared) => match found(cat) {
            Some(From::Key(k)) => key(k),
            Some(_) => Reads::BUILT,
            None => Reads::NEAR,
        },
        Some(From::Key(k)) => key(k),
        Some(_) => Reads::BUILT,
    }
}

/// What an element's value `key` of its JSON reads.
fn key(key: &str) -> Reads {
    match key {
        "id" | "type" | "object" | "mark" | "name" | "offset" | "system" | "sill" | "width" | "depth" | "height" | "length" => Reads::NEAR,
        "thickness" | "head_height" | "nominal_size" | "slope" | "line_style" | "perimeter" | "library_part_name" => Reads::NEAR,
        "preview_plan" | "preview_front" | "preview_rear" | "preview_axo" | "faces" | "edges" => Reads::NEAR,
        "profile" | "section_area_cm2" | "weight_kg_m" | "weight_kg" => Reads::NEAR,
        "work_plane" | "offset_from_host" | "distribution_system" | "mains" | "slots" => Reads::NEAR,
        "shared_east" | "shared_north" | "shared_elevation" => Reads::NEAR,
        "room_number" | "room_name" | "from_room_number" | "to_room_number" => Reads::ROOMS,
        "area_m2" | "openings_area_m2" | "plan_area_m2" | "volume_m3" | "net_volume_m3" | "plan_perimeter" => Reads::SOLIDS,
        _ => Reads::BUILT,
    }
}

/// Whether element `e`'s row reads further than its fields say: a wall or a column attached to a roof or a floor, which its
/// heights follow. It is made again after every edit, unless the solids say it is reached.
pub(super) fn loose(e: &Element) -> bool {
    match e {
        Element::Wall(w) => w.attach_base.is_some() || w.attach_top.is_some(),
        _ => e.column().is_some_and(|c| c.attach_base.is_some() || c.attach_top.is_some()),
    }
}

/// Whether level `a` became `b` in no more than how its plan is drawn: cropped, a category hidden.
fn only_its_plan(a: &Level, b: &Level) -> bool {
    let plan = Level {
        crop: b.crop,
        crop_visible: b.crop_visible,
        graphics: b.graphics.clone(),
        section_box: b.section_box,
        underlay: b.underlay.clone(),
        ..a.clone()
    };
    plan == *b
}

/// What is kept of an element's solid: the box round it, and a number told from its faces, which another solid's isn't.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Body {
    at: Option<[P3; 2]>,
    stamp: u64,
}

impl Body {
    fn of(m: &Model, id: Id, e: &Element, index: &crate::walls::Index) -> Body {
        let faces = crate::view3d::construction_faces_in(m, id, e, Some(index));
        if faces.is_empty() {
            return Body::default();
        }
        let mut told = std::hash::DefaultHasher::new();
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for (face, corners) in &faces {
            face.hash(&mut told);
            for p in corners {
                for k in 0..3 {
                    p[k].to_bits().hash(&mut told);
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
        }
        Body { at: Some([lo, hi]), stamp: told.finish() }
    }
}

/// Where every element's solid is, and what tells it from another.
#[derive(Default)]
pub(super) struct Solids(BTreeMap<Id, Body>);

/// Elements enough that their solids are made on every core.
const SPREAD: usize = 32;

impl Solids {
    fn of(m: &Model) -> Solids {
        let all: Vec<(Id, &Element)> = m.elements.iter().filter(|(_, e)| crate::view3d::draws(e)).map(|(id, e)| (*id, e)).collect();
        Solids(bodies(m, &all, &m.wall_index()).into_iter().collect())
    }

    /// The elements of `ids`, and those whose solids come within [`crate::view3d::again::REACH`] of theirs: all that faces of
    /// `ids` may lie against.
    pub(super) fn round(&self, ids: &BTreeSet<Id>) -> BTreeSet<Id> {
        let grow = crate::view3d::again::REACH;
        let boxes: Vec<[P3; 2]> =
            ids.iter().filter_map(|id| self.0.get(id)?.at).map(|[lo, hi]| [lo.map(|v| v - grow), hi.map(|v| v + grow)]).collect();
        let mut out = self.touching(&boxes);
        out.extend(ids);
        out
    }
}

fn bodies(m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> Vec<(Id, Body)> {
    let one = |&(id, e): &(Id, &Element)| (id, Body::of(m, id, e, index));
    match (elements.len() >= SPREAD).then(crate::view3d::render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_iter().map(one).collect())
        }
        None => elements.iter().map(one).collect(),
    }
}

impl Kept for Solids {
    type Of = Body;

    fn bounds(&self, id: Id) -> Option<[P3; 2]> {
        self.0.get(&id)?.at
    }

    fn touching(&self, boxes: &[[P3; 2]]) -> BTreeSet<Id> {
        let reach = Reach::of(boxes);
        self.0.iter().filter(|(_, b)| b.at.is_some_and(|b| reach.touches(&b))).map(|(id, _)| *id).collect()
    }

    fn make(&self, m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Body> {
        let solid: Vec<(Id, &Element)> = elements.iter().filter(|(_, e)| crate::view3d::draws(e)).copied().collect();
        bodies(m, &solid, index).into_iter().collect()
    }

    fn differs(&self, id: Id, made: Option<&Body>) -> bool {
        self.0.get(&id).copied().unwrap_or_default() != made.copied().unwrap_or_default()
    }

    fn bounds_of(made: &Body) -> Option<[P3; 2]> {
        made.at
    }
}

/// What one edit reached.
struct Step {
    /// The elements it made, changed or took away.
    changed: BTreeSet<Id>,
    /// Those, what points at them, straight or through another, and what they point at.
    near: BTreeSet<Id>,
    /// The elements whose solids, or what is measured of them, may differ; none where any may.
    solids: Option<BTreeSet<Id>>,
    /// Whether a room may be bounded, numbered or named otherwise.
    rooms: bool,
    /// Whether any of it is built, not only drawn.
    built: bool,
}

/// Where a schedule's rows stand among the edits: they are of the project as it was then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    epoch: u64,
    step: usize,
}

/// The most edits kept: a schedule further behind is made whole.
const STEPS: usize = 64;

/// The edits of a project since a setting of it last changed, and the project as the last of them left it.
#[derive(Default)]
pub(super) struct Edits {
    of: Option<Model>,
    /// The state of the elements of the model it was copied from.
    state: (u64, u64),
    epoch: u64,
    /// How many steps came before the first kept.
    first: usize,
    steps: VecDeque<Step>,
    solids: Option<Solids>,
    /// Whether a schedule reads the solids, so that the next edit must say which of them it reached.
    wanted: bool,
}

impl Edits {
    /// Where `m` stands: at the last edit, brought up to it by what changed since.
    pub(super) fn follow(&mut self, m: &Model) -> At {
        if let Some(of) = &self.of
            && self.state == m.elements.state()
            && settings(of, m).is_some_and(|told| told.is_empty())
        {
            return self.now();
        }
        let step = self.of.as_ref().and_then(|before| step(before, m, &mut self.solids, self.wanted));
        match step {
            Some(step) => {
                self.steps.push_back(step);
                while self.steps.len() > STEPS {
                    self.steps.pop_front();
                    self.first += 1;
                }
            }
            None => {
                self.epoch += 1;
                self.first = 0;
                self.steps.clear();
                self.solids = None;
            }
        }
        let mut of = m.clone();
        of.derived = m.derived.apart();
        self.of = Some(of);
        self.state = m.elements.state();
        self.now()
    }

    fn now(&self) -> At {
        At { epoch: self.epoch, step: self.first + self.steps.len() }
    }

    /// The elements whose rows, which read `reads`, may differ since `at`; none where any may.
    pub(super) fn since(&self, at: At, reads: Reads) -> Option<BTreeSet<Id>> {
        if at.epoch != self.epoch {
            return None;
        }
        let mut out = BTreeSet::new();
        for step in self.steps.iter().skip(at.step.checked_sub(self.first)?) {
            if reads.all && !step.changed.is_empty() || reads.built && step.built || reads.rooms && step.rooms {
                return None;
            }
            out.extend(&step.near);
            if reads.solids {
                out.extend(step.solids.as_ref()?);
            }
        }
        Some(out)
    }

    /// Has the edits from here on say which solids they reach.
    pub(super) fn want_solids(&mut self) {
        self.wanted = true;
    }

    /// Where the solids are, as the last edit left them.
    pub(super) fn solids(&self) -> Option<&Solids> {
        self.solids.as_ref()
    }
}

/// The elements told apart by what the project keeps of each beside it (its layer, the library part it came from), where
/// nothing else a row reads differs between `before` and `m`; none where something does.
fn settings(before: &Model, m: &Model) -> Option<BTreeSet<Id>> {
    let (a, b) = (&before.project_layers, &m.project_layers);
    let (s, t) = (&before.source_inputs, &m.source_inputs);
    let inputs = std::sync::Arc::ptr_eq(s, t);
    if a.catalogue != b.catalogue || !inputs && s.tables != t.tables {
        return None;
    }
    // What no row reads: how views are drawn, listed and printed.
    let mut same = before.clone();
    same.project_layers = b.clone();
    same.source_inputs = t.clone();
    same.pinned = m.pinned.clone();
    same.browser = m.browser.clone();
    same.browser_schemes = m.browser_schemes.clone();
    same.print_sets = m.print_sets.clone();
    same.publish_sets = m.publish_sets.clone();
    same.view_templates = m.view_templates.clone();
    same.view_filters = m.view_filters.clone();
    same.line_weights = m.line_weights.clone();
    same.object_styles = m.object_styles.clone();
    same.halftone = m.halftone;
    if !m.same_settings(&same) {
        return None;
    }
    let mut out = BTreeSet::new();
    let mut tell = |g: &crate::model::Guid| out.extend([before, m].iter().filter_map(|m| m.elements.id(*g)));
    apart(&a.members, &b.members, &mut tell);
    if !inputs {
        apart(&s.placements, &t.placements, &mut tell);
    }
    Some(out)
}

/// Tells `tell` each key that `a` and `b` don't have the same of.
fn apart<K: Ord, V: PartialEq>(a: &BTreeMap<K, V>, b: &BTreeMap<K, V>, tell: &mut impl FnMut(&K)) {
    if a == b {
        return;
    }
    a.iter().filter(|(k, v)| b.get(*k) != Some(*v)).for_each(|(k, _)| tell(k));
    b.keys().filter(|k| !a.contains_key(*k)).for_each(tell);
}

/// What the edit from `before` to `m` reached, `solids` brought up to it where they are `wanted`; none where it may be anything.
fn step(before: &Model, m: &Model, solids: &mut Option<Solids>, wanted: bool) -> Option<Step> {
    let mut changed = settings(before, m)?;
    // Of those touched, the ones that came out otherwise.
    let touched = m.elements.revision_snapshot().changed_since(&before.elements.revision_snapshot());
    let differ = |id: &Id| m.elements.get(*id) != before.elements.get(*id) || m.elements.guid(*id) != before.elements.guid(*id);
    changed.extend(touched.into_iter().filter(differ));
    let drawn = |e: &Element| DRAWN.contains(&e.category());
    let of = [before, m];
    let built = |id: &Id| match of.map(|m| m.elements.get(*id)) {
        [Some(Element::Level(a)), Some(Element::Level(b))] if only_its_plan(a, b) => false,
        states => !states.into_iter().flatten().all(drawn),
    };
    let real: BTreeSet<Id> = changed.iter().filter(|id| built(id)).copied().collect();
    // A level holds up every element on it, by its name and its height.
    if real.iter().any(|id| of.iter().any(|m| matches!(m.elements.get(*id), Some(Element::Level(_))))) {
        return None;
    }
    let mut near = changed.clone();
    let mut next: Vec<Id> = real.iter().copied().collect();
    let lookups = of.map(Model::lookup);
    while let Some(id) = next.pop() {
        for (m, lookup) in of.iter().zip(&lookups) {
            let Some(g) = m.elements.guid(id) else { continue };
            next.extend(lookup.referrers(&g).filter(|id| near.insert(*id)));
        }
    }
    for id in &real {
        for (m, lookup) in of.iter().zip(&lookups) {
            for g in m.elements.get(*id).into_iter().flat_map(Element::refs) {
                near.extend(m.elements.id(g));
                // What shares its host with it: of two openings that meet, the first is measured whole.
                if m.elements.id(g).and_then(|id| m.elements.get(id)).is_some_and(crate::view3d::draws) {
                    near.extend(lookup.referrers(&g));
                }
            }
        }
    }
    let room = |id: &Id| of.iter().any(|m| matches!(m.elements.get(*id), Some(Element::Room(_))));
    let has_rooms = of.iter().any(|m| m.elements.values().any(|e| matches!(e, Element::Room(_))));
    let rooms = real.iter().any(room)
        || has_rooms && !real.is_empty() && crate::rooms::dirty_levels(m, before).is_none_or(|levels| !levels.is_empty());
    let reached = if wanted {
        let mut kept = solids.take().unwrap_or_else(|| Solids::of(before));
        match crate::view3d::made_again_of(&kept, before, m, &real, &|| false) {
            MadeAgain::Some(made) => {
                let reached = made.keys().copied().collect();
                for (id, body) in made {
                    if m.elements.contains_key(id) && body != Body::default() {
                        kept.0.insert(id, body);
                    } else {
                        kept.0.remove(&id);
                    }
                }
                *solids = Some(kept);
                Some(reached)
            }
            // So much of it that all of it is made again.
            _ => None,
        }
    } else {
        *solids = None;
        None
    };
    let built = !real.is_empty();
    Some(Step { changed, near, solids: reached, rooms, built })
}
