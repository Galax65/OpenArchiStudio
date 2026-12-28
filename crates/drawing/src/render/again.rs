//! A plan drawn again after an edit from its draw before: the elements the edit changed, those whose boxes come near what it
//! changed, and what points at them drawn again, each primitive put in its place among those kept by the pass it was drawn in
//! and the element that pass drew ([`Drawing::stage`]). The rest of the plan is kept as it was drawn.
//!
//! What it draws is what drawing the whole plan again draws, primitive for primitive: tests hold every plan drawn again to the
//! whole draw (the twin in [`draw_kept`]). Where it can't know what an edit reaches (the plan's view, a level or a link changed, a
//! kind of element of no box changed where the plan doesn't draw it, a filled region over the model's ink, a property line clear of
//! the rooms' labels), the whole plan is drawn again.

use super::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::sync::Arc;

/// How far round what an edit changed elements are drawn again, mm: what joins it or touches it, with room to spare.
const AROUND: f64 = 100.0;

/// The most elements an edit may change before the whole plan is drawn again: past them, drawing again costs as much.
const MOST: usize = 2000;

/// How many times what an edit changed may be found to reach farther than first thought before the whole plan is drawn again.
const TRIES: usize = 3;

/// How a plan is drawn: what a kept draw must match to be drawn again from.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct How {
    pub(crate) key: Guid,
    pub(crate) view: View,
    pub(crate) up: bool,
    pub(crate) k: f32,
    pub(crate) n: f64,
    pub(crate) titled: bool,
    pub(crate) near: Option<[f64; 4]>,
    pub(crate) canvas: bool,
}

/// A plan's draw kept with the model it was drawn of: what the next draw of the same view draws again from
/// ([`super::draw_near_kept`]).
pub struct PlanKept {
    model: Arc<Model>,
    how: How,
    raw: Raw,
    /// Bounds of dimension witnesses from this view, before projection.
    witnesses: crate::dims3d::Witnesses,
    /// Each element the plan looked at that has a box in plan, mm: its own ([`plan_box`]) grown to what it drew.
    boxes: BTreeMap<Id, [f64; 4]>,
    #[cfg(any(test, feature = "oracles"))]
    pub again: bool,
    /// How many hosts of dimensions it didn't measure anew.
    #[cfg(any(test, feature = "oracles"))]
    pub hosts_kept: usize,
}

impl PlanKept {
    /// Keep a complete drawing across a change to an opening's mark alone.
    /// The plan draws the mark through a tag or a property filter. A tag is
    /// a referrer, and all filters are checked even on views using a template.
    pub fn advance_marks(&mut self, model: &Arc<Model>) -> bool {
        let before = &self.model;
        let crate::ids::Changed::Ids(ids) = model.elements.changed_since(&before.elements) else { return false };
        if ids.is_empty() || ids.len() > MOST {
            return false;
        }
        for &id in &ids {
            let (a, b) = match (before.elements.get(id), model.elements.get(id)) {
                (Some(Element::Door(a)), Some(Element::Door(b))) | (Some(Element::Window(a)), Some(Element::Window(b))) => (a, b),
                _ => return false,
            };
            if a.mark == b.mark || before.guid(id) != model.guid(id) {
                return false;
            }
            let mut marked = a.clone();
            marked.mark.clone_from(&b.mark);
            if marked != *b {
                return false;
            }
        }
        let rules = model.project_layers.overrides.catalogue.rules.values().filter_map(|r| r.properties.as_ref());
        if model.view_filters.values().chain(rules).any(|filter| filter.rules.iter().any(|r| r.field == "Mark"))
            || !model.same_settings(before)
        {
            return false;
        }
        // All GUIDs and all references are identical in the two models.
        let lookup = before.lookup();
        if ids.iter().any(|&id| lookup.referrers(&before.guid(id)).next().is_some()) {
            return false;
        }
        self.model = Arc::clone(model);
        true
    }
}

/// Plan `how` of `m`, and what is kept of it: drawn again from `kept` where that is a draw of the same plan, else whole.
pub(crate) fn draw_kept(m: &Arc<Model>, how: How, kept: Option<PlanKept>) -> (Drawing, PlanKept) {
    let mut witnesses = crate::dims3d::Witnesses::default();
    let mut kept = kept;
    // What its dimensions measure is the model's, whatever part of the plan is looked at and at any scale.
    if let Some(k) = kept.as_mut().filter(|k| Arc::ptr_eq(&k.model, m) && k.how.key == how.key) {
        witnesses = std::mem::take(&mut k.witnesses);
    }
    let found = kept.filter(|k| k.how == how && !k.raw.whole).and_then(|k| again(m, k, &mut witnesses));
    #[cfg(any(test, feature = "oracles"))]
    let again = found.is_some();
    let (raw, boxes) = match found {
        Some(found) => found,
        None => {
            let raw = plan_raw(m, how.key, how.view, how.up, how.k, how.n, true, how.near, None, how.canvas);
            let boxes = boxes_of(m, &raw, None);
            (raw, boxes)
        }
    };
    #[cfg(any(test, feature = "oracles"))]
    let hosts_kept = witnesses.len();
    let d = plan_finish(m, how.key, how.up, how.titled, raw.d.copy(), &raw.underlay, &mut witnesses);
    // Its twin, which tests hold it to: the whole plan drawn again.
    #[cfg(any(test, feature = "oracles"))]
    #[allow(clippy::panic)]
    if crate::oracles::held() && again {
        let whole = plan_raw(m, how.key, how.view, how.up, how.k, how.n, true, how.near, None, how.canvas);
        for ((a, x), (b, y)) in raw.outlines.iter().zip(&whole.outlines) {
            assert!(a == b && x == y, "a plan drawn again has another outline of {a} ({b}): {x:?} / {y:?}");
        }
        assert_eq!(raw.outlines.len(), whole.outlines.len(), "a plan drawn again has other outlines");
        assert!(raw.edges == whole.edges, "a plan drawn again has other inked edges");
        let whole_boxes = boxes_of(m, &whole, None);
        assert_eq!(raw.elements, whole.elements, "a plan drawn again looks at other elements than the whole plan drawn again");
        assert_eq!(raw.underlay, whole.underlay, "a plan drawn again has another underlay");
        assert_eq!(boxes, whole_boxes, "a plan drawn again keeps other boxes than the whole plan's");
        let whole = plan_finish(m, how.key, how.up, how.titled, whole.d, &whole.underlay, &mut Default::default());
        if let Some(i) = first_difference(&d, &whole) {
            let say = |d: &Drawing, raw: &Drawing| {
                let kind = |p: Option<&Prim>| match p {
                    Some(Prim::Line { pts, width, color, dash, .. }) => {
                        format!("line {} pts w {width} {color:?} dash {dash:?} {:?}", pts.len(), pts.first())
                    }
                    Some(Prim::Fill { rings, color, .. }) => {
                        format!("fill {} rings {color:?} {:?}", rings.len(), rings.first().and_then(|r| r.first()))
                    }
                    Some(Prim::Text { .. }) => "text".into(),
                    Some(Prim::Image { .. }) => "image".into(),
                    None => "none".into(),
                };
                format!(
                    "{} owner {:?} part {:?} pen {:?} sub {:?}; raw stage {:?} drawer {:?}",
                    kind(d.prims.get(i)),
                    d.owners.get(i),
                    d.parts.get(i),
                    d.pens.get(i),
                    d.subs.get(i),
                    raw.stages.get(i),
                    raw.drawers.get(i)
                )
            };
            let whole_raw = plan_raw(m, how.key, how.view, how.up, how.k, how.n, true, how.near, None, how.canvas);
            let mut wr = whole_raw.d;
            wr.mark();
            for j in i.saturating_sub(6)..i + 6 {
                let k = |d: &Drawing| match d.prims.get(j) {
                    Some(Prim::Line { pts, .. }) => format!("L{} {:?}", pts.len(), pts.first()),
                    Some(Prim::Fill { rings, .. }) => format!("F{}", rings.len()),
                    _ => "?".into(),
                };
                eprintln!(
                    "{j}: again {:?} {:?} {} | whole {:?} {:?} {}",
                    raw.d.stages.get(j),
                    raw.d.drawers.get(j),
                    k(&raw.d),
                    wr.stages.get(j),
                    wr.drawers.get(j),
                    k(&wr)
                );
            }
            panic!(
                "a plan drawn again isn't the whole plan drawn again: primitive {i} of {} (whole {})\n again: {}\n whole: {}",
                d.prims.len(),
                whole.prims.len(),
                say(&d, &raw.d),
                say(&whole, &wr),
            );
        }
    }
    let kept = PlanKept {
        model: Arc::clone(m),
        how,
        raw,
        witnesses,
        boxes,
        #[cfg(any(test, feature = "oracles"))]
        again,
        #[cfg(any(test, feature = "oracles"))]
        hosts_kept,
    };
    (d, kept)
}

/// The kinds of element a plan never reads to draw another: what an edit to one changes is its own drawing, and what points at it.
fn inert(e: &Element) -> bool {
    matches!(
        e,
        Element::Dimension(_)
            | Element::Dimension3D(_)
            | Element::Tag(_)
            | Element::Text(_)
            | Element::Spot(_)
            | Element::DetailLine(_)
            | Element::FilledRegion(_)
            | Element::DetailGroup(_)
            | Element::RepeatingDetail(_)
            | Element::ModelGroup(_)
            | Element::Section(_)
            | Element::Elevation(_)
            | Element::Sheet(_)
            | Element::Viewport(_)
            | Element::Schedule(_)
            | Element::View3D(_)
            | Element::DetailView(_)
            | Element::PlanView(_)
            | Element::Circuit(_)
            | Element::PanelSchedule(_)
            | Element::RebarDetail(_)
            | Element::ProjectInfo(_)
            | Element::Grid(_)
            | Element::RefPlane(_)
            | Element::Room(_)
            | Element::PointCloud(_)
            | Element::CadImport(_)
            | Element::Image(_)
    )
}

/// The kinds a plan draws under or in front of all the rest, of no pass of their own elements.
fn under(e: &Element) -> bool {
    matches!(e, Element::PointCloud(_) | Element::CadImport(_) | Element::Image(_))
}

/// The kinds of which a plan draws all or none again: one's drawing reads every other's (a reference plane's name moves out of
/// another's way, a bar seen where another was is drawn once, a region keeps no ink under a masking one drawn before it).
fn together(e: &Element) -> bool {
    matches!(e, Element::RefPlane(_) | Element::Rebar(_) | Element::FilledRegion(_))
}

fn meets(a: &[f64; 4], b: &[f64; 4], by: f64) -> bool {
    a[0] - by <= b[2] && b[0] <= a[2] + by && a[1] - by <= b[3] && b[1] <= a[3] + by
}

fn union(a: Option<[f64; 4]>, b: Option<[f64; 4]>) -> Option<[f64; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]),
        (a, b) => a.or(b),
    }
}

/// Whether an element is among a set, asked of each primitive in order: a pass's primitives come element by element, so the set
/// is asked once a run of them.
struct Among<'a> {
    set: Option<&'a HashSet<Id>>,
    last: Option<(Id, bool)>,
}

impl<'a> Among<'a> {
    /// Among `set`; none, every element.
    fn new(set: Option<&'a HashSet<Id>>) -> Among<'a> {
        Among { set, last: None }
    }

    fn holds(&mut self, id: Id) -> bool {
        let Some(set) = self.set else { return true };
        match self.last {
            Some((last, holds)) if last == id => holds,
            _ => {
                let holds = set.contains(&id);
                self.last = Some((id, holds));
                holds
            }
        }
    }
}

/// What each element drew in `d`, by the passes that drew for it: the box of its primitives, mm.
fn drawn_boxes(d: &Drawing, only: Option<&HashSet<Id>>) -> BTreeMap<Id, [f64; 4]> {
    let mut px: BTreeMap<Id, [f32; 4]> = BTreeMap::new();
    let mut among = Among::new(only);
    for (prim, drawer) in d.prims.iter().zip(&d.drawers) {
        let Some(id) = drawer else { continue };
        if !among.holds(*id) {
            continue;
        }
        let b = pick::bounds(prim);
        if !(b[0] <= b[2] && b[1] <= b[3]) || !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let e = px.entry(*id).or_insert(b);
        *e = [e[0].min(b[0]), e[1].min(b[1]), e[2].max(b[2]), e[3].max(b[3])];
    }
    px.into_iter()
        .filter_map(|(id, b)| {
            let corners = [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])].map(|q| d.view.mm(q));
            let lo = corners.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
            let hi = corners.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
            let b = [lo.0, lo.1, hi.0, hi.1];
            b.iter().all(|v| v.is_finite()).then_some((id, b))
        })
        .collect()
}

/// The boxes of the elements `raw` looked at: each one's own grown to what it drew; of those in `only`, else all.
fn boxes_of(m: &Model, raw: &Raw, only: Option<&HashSet<Id>>) -> BTreeMap<Id, [f64; 4]> {
    use rayon::prelude::*;
    let drawn = drawn_boxes(&raw.d, only);
    let ids: Vec<Id> = raw.elements.iter().copied().filter(|id| only.is_none_or(|o| o.contains(id))).collect();
    ids.into_par_iter()
        .filter_map(|id| {
            let own = m.elements.get(id).and_then(|e| plan_box(m, id, e));
            union(own, drawn.get(&id).copied()).map(|b| (id, b))
        })
        .collect()
}

/// An unhosted instance moved in plan cannot change a wall or another body
/// unless it is referenced. A 3D document may list it, and a projected dimension
/// may refer to it: the latter is resolved anew after replacing its witness.
/// Regions keeping model ink and names avoiding outlines need the usual pass.
fn independent_moves(m: &Model, before: &Model, old: &Raw, changed: &BTreeSet<Id>) -> bool {
    if !changed.iter().all(|&id| m.independent_move(before, id)) {
        return false;
    }
    !old.elements.iter().any(|id| match m.elements.get(*id) {
        Some(Element::FilledRegion(r)) => !r.overlay,
        Some(Element::RefPlane(p)) => !p.name.is_empty(),
        _ => false,
    })
}

/// `kept` drawn again for `m`, with the boxes of what it looks at; none where it must be drawn whole.
fn again(m: &Arc<Model>, kept: PlanKept, witnesses: &mut crate::dims3d::Witnesses) -> Option<(Raw, BTreeMap<Id, [f64; 4]>)> {
    let PlanKept { model: before, how, raw: mut old, mut boxes, witnesses: mut saved, .. } = kept;
    let changed = match m.changed_since(&before) {
        crate::ids::Changed::Ids(ids) => ids,
        crate::ids::Changed::All => return None,
    };
    if changed.is_empty() {
        return Some((old, boxes));
    }
    if changed.len() > MOST {
        return None;
    }
    let level = m.plan_level(how.key).map_or(how.key, |l| m.guid(l));
    let parent = match m.elements.get(how.key) {
        Some(Element::PlanView(crate::model::PlanView { parent: Some(p), .. })) => Some(*p),
        _ => None,
    };
    // Where the edit is: each changed element's box before and after; a room's point, which may now be in another's region.
    let mut reach: Vec<[f64; 4]> = Vec::new();
    let mut again_under = false;
    let points = |p: P2| [p.0, p.1, p.0, p.1];
    for &id in &changed {
        let (was, is) = (before.elements.get(id), m.elements.get(id));
        for (model, e) in [(&*before, was), (&**m, is)] {
            let Some(e) = e else { continue };
            let g = model.guid(id);
            // What the whole plan reads: its view, its parent's, a level, a linked model.
            if matches!(e, Element::Level(_) | Element::Link(_)) || g == how.key || Some(g) == parent || g == level {
                return None;
            }
            again_under |= under(e);
            if let Element::Room(r) = e {
                reach.push(points(r.point));
            }
        }
        let own = union(was.and_then(|e| plan_box(&before, id, e)), is.and_then(|e| plan_box(m, id, e)));
        let b = union(own, boxes.get(&id).copied());
        match b {
            Some(b) => reach.push(b),
            // Of no box and drawn nowhere in the plan: only a kind no other's drawing reads.
            None if was.into_iter().chain(is).all(inert) => {}
            None => return None,
        }
    }
    let range = plan_range_of(m, how.key, level, how.up);
    let old_elements: BTreeSet<Id> = old.elements.iter().copied().collect();
    let lookups = [m.lookup(), before.lookup()];
    let changed_set: HashSet<Id> = changed.iter().copied().collect();
    let isolated = independent_moves(m, &before, &old, &changed);
    let mut only = if isolated { changed.clone() } else { to_draw([m, &before], &old, &boxes, &changed, &reach, &lookups) };
    // What is kept of the draw before, taken from as the plan drawn again is put together.
    let mut base = Old::new(std::mem::replace(&mut old.d, Drawing::new(how.view)), HashSet::new(), again_under);
    base.keep_union = isolated;
    for _ in 0..TRIES {
        // Which of them the plan shows now: the rest look at what they did.
        let mut components = crate::component_geometry::Components::new(m);
        let candidates: Vec<(Id, &Element)> = only.iter().filter_map(|id| Some((*id, m.elements.get(*id)?))).collect();
        let near = near_only(m, candidates, how.near);
        let shown: BTreeSet<Id> = if how.up {
            near.into_iter().map(|(id, _)| id).collect()
        } else {
            plan_filter(m, how.key, level, &range, &mut components, near.into_iter()).into_iter().map(|(id, _)| id).collect()
        };
        let ids: BTreeSet<Id> = old_elements.iter().copied().filter(|id| !only.contains(id)).chain(shown).collect();
        let elements: Vec<(Id, &Element)> = ids.iter().filter_map(|id| Some((*id, m.elements.get(*id)?))).collect();
        if elements.len() != ids.len() {
            return None;
        }
        let coloured = old.coloured.iter().any(|id| !only.contains(id));
        let outlines = old.outlines.iter().filter(|(id, _)| !only.contains(id)).cloned().collect();
        let only_set: HashSet<Id> = only.iter().copied().collect();
        base.only.clone_from(&only_set);
        let redraw =
            Redraw { elements, only: only_set, outlines, coloured, under: again_under, base: Some(&mut base), free_only: isolated };
        let new = plan_raw(m, how.key, how.view, how.up, how.k, how.n, true, how.near, Some(redraw), how.canvas);
        if new.whole || (coloured || !new.coloured.is_empty()) != !old.coloured.is_empty() {
            return None;
        }
        if !isolated {
            // What the changed elements draw now may reach past their boxes: drawn again with what is near that too.
            reach.extend(drawn_boxes(&new.d, Some(&changed_set)).into_values());
            let mut more = to_draw([m, &before], &old, &boxes, &changed, &reach, &lookups);
            // An outline next to one drawn again whose inked edges changed too, as a corner carried on along another's changed.
            more.extend(changed_edges(&old.edges, &new.edges, &only));
            if !more.is_subset(&only) {
                // What the regions drawn again took of the draw before is still in it, copied: free to take again.
                base.taken.iter_mut().for_each(|t| *t = false);
                only.extend(more);
                continue;
            }
        }
        let merged = merge(base, old, new)?;
        // What its dimensions measure as it was: hosts the edit is not near and which point at nothing it changed. One the plan
        // doesn't look at is measured again, as what is near it isn't known here.
        saved.retain(|id, _| if isolated { !changed.contains(id) } else { !only.contains(id) && boxes.contains_key(id) });
        *witnesses = saved;
        // The boxes of what was drawn again, the rest as they were.
        boxes.retain(|id, _| !only.contains(id) && ids.contains(id));
        let only_set: HashSet<Id> = only.iter().copied().collect();
        boxes.extend(boxes_of(m, &merged, Some(&only_set)));
        return Some((merged, boxes));
    }
    None
}

/// The elements not in `only` whose inked edges in `new` aren't those in `old`.
fn changed_edges(old: &[(Id, Vec<Vec<P2>>)], new: &[(Id, Vec<Vec<P2>>)], only: &BTreeSet<Id>) -> BTreeSet<Id> {
    fn by(runs: &[(Id, Vec<Vec<P2>>)]) -> BTreeMap<Id, Vec<&Vec<Vec<P2>>>> {
        let mut out: BTreeMap<Id, Vec<&Vec<Vec<P2>>>> = BTreeMap::new();
        for (id, r) in runs {
            out.entry(*id).or_default().push(r);
        }
        out
    }
    let (was, now) = (by(old), by(new));
    now.into_iter().filter(|(id, r)| !only.contains(id) && was.get(id) != Some(r)).map(|(id, _)| id).collect()
}

/// The elements to draw again after an edit that changed `changed`, whose boxes are `reach`: those, those near, the rooms whose
/// regions are near or that have none, and what points at any of them; of a kind drawn together, all.
fn to_draw(
    [m, before]: [&Model; 2],
    old: &Raw,
    boxes: &BTreeMap<Id, [f64; 4]>,
    changed: &BTreeSet<Id>,
    reach: &[[f64; 4]],
    lookups: &[Arc<crate::derived::Lookup>; 2],
) -> BTreeSet<Id> {
    let near = |b: &[f64; 4]| reach.iter().any(|r| meets(r, b, AROUND));
    let mut only: BTreeSet<Id> = changed.iter().copied().filter(|id| m.elements.get(*id).is_some()).collect();
    only.extend(boxes.iter().filter(|(_, b)| near(b)).map(|(id, _)| *id));
    only.extend(old.rooms.iter().filter(|(_, b)| b.as_ref().is_none_or(near)).map(|(id, _)| *id));
    // What points at them, and at what points at them, now or before the edit.
    let mut todo: Vec<Id> = only.iter().copied().chain(changed.iter().copied()).collect();
    while let Some(id) = todo.pop() {
        let g = m.elements.guid(id).or_else(|| before.elements.guid(id));
        for r in lookups.iter().flat_map(|l| g.into_iter().flat_map(|g| l.referrers(&g).collect::<Vec<_>>())) {
            if m.elements.get(r).is_some() && only.insert(r) {
                todo.push(r);
            }
        }
    }
    if only.iter().any(|id| m.elements.get(*id).is_some_and(together)) {
        only.extend(old.elements.iter().copied().filter(|id| m.elements.get(*id).is_some_and(together)));
    }
    // A reference plane's name keeps off the elevation marks and the components' lines: one changed, the planes are named again.
    let in_the_way = |m: &Model, id: Id| matches!(m.elements.get(id), Some(Element::Component(_) | Element::Elevation(_)));
    if changed.iter().any(|&id| in_the_way(m, id) || in_the_way(before, id)) {
        only.extend(old.elements.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::RefPlane(_)))));
    }
    only
}

/// The order of a primitive of pass `stage`, owned by `owner`, drawn for `drawer`: the model's layer first, what links build first
/// in it ([`Drawing::linked_under`]), then by pass and element.
fn order(stage: u16, owner: Option<Id>, drawer: Option<Id>) -> (bool, bool, u16, Option<Id>) {
    if stage < stage::REGION { (false, !owner.is_some_and(crate::link::is_linked), stage, drawer) } else { (true, false, stage, drawer) }
}

/// Whether pass `stage` is drawn for no one element, all again whenever the plan is.
fn whole_pass(stage: u16) -> bool {
    matches!(stage, stage::UNION | stage::ORIGIN)
}

/// A draw before, whose primitives are taken from as a plan drawn again is put together ([`splice`]).
pub(crate) struct Old {
    d: Drawing,
    subs: Vec<Option<&'static str>>,
    /// Those taken already.
    taken: Vec<bool>,
    /// The elements drawn again, whose primitives aren't kept.
    only: HashSet<Id>,
    /// Whether the scans, pictures and CAD drawings are drawn again.
    under: bool,
    /// A free placement neither changes cuts nor moves the site origins.
    keep_union: bool,
}

impl Old {
    fn new(mut d: Drawing, only: HashSet<Id>, under: bool) -> Old {
        d.mark();
        let subs = d.take_subs();
        let taken = vec![false; d.prims.len()];
        Old { d, subs, taken, only, under, keep_union: false }
    }

    /// Whether its primitive `i` is kept, `again` saying whether an element is drawn again; none where it is of no pass, or of
    /// a pass of one element each and of none.
    fn keeps(&self, i: usize, again: &mut Among) -> Option<bool> {
        let (stage, drawer) = (*self.d.stages.get(i)?, *self.d.drawers.get(i)?);
        Some(match stage {
            s if whole_pass(s) => self.keep_union,
            stage::BEHIND | stage::FRONT => !self.under,
            0 => return None,
            _ => !again.holds(drawer?),
        })
    }
}

/// A move of freestanding components can leave the sequence of all marks
/// unchanged. Replace those slots in place, even on a plan whose other passes
/// use a custom stacking order. Reject any change in count, pass or ownership.
fn replace_moved(old: &mut Old, new: &mut Drawing) -> bool {
    if !old.keep_union || old.under || old.taken.iter().any(|&t| t) {
        return false;
    }
    let mut slots = Vec::with_capacity(new.prims.len());
    for (i, &drawer) in old.d.drawers.iter().enumerate() {
        if !drawer.is_some_and(|id| old.only.contains(&id)) {
            continue;
        }
        let j = slots.len();
        if j >= new.prims.len()
            || old.d.stages[i] != stage::COMPONENT
            || new.stages[j] != stage::COMPONENT
            || new.drawers[j] != drawer
            || old.d.owners[i] != new.owners[j]
        {
            return false;
        }
        slots.push(i);
    }
    if slots.len() != new.prims.len() {
        return false;
    }
    let subs = new.take_subs();
    for (j, i) in slots.into_iter().enumerate() {
        std::mem::swap(&mut old.d.prims[i], &mut new.prims[j]);
        old.d.parts[i] = new.parts[j];
        old.d.pens[i] = new.pens[j];
        old.subs[i] = subs[j];
    }
    new.prims = std::mem::take(&mut old.d.prims);
    new.parts = std::mem::take(&mut old.d.parts);
    new.owners = std::mem::take(&mut old.d.owners);
    new.pens = std::mem::take(&mut old.d.pens);
    new.subs = std::mem::take(&mut old.subs);
    new.stages = std::mem::take(&mut old.d.stages);
    new.drawers = std::mem::take(&mut old.d.drawers);
    true
}

/// The primitives of `old` and `new` of passes before `upto`, each in its place: `old`'s but those of the elements drawn again and
/// of the passes drawn whole again, and all `new`'s; `new` holds them after, and its primitives of later passes. None where a
/// primitive isn't of the pass and element it should be. `copy`: `old`'s copied, so a draw that finds it must reach farther can
/// begin again from the whole draw before; else moved.
pub(crate) fn splice(old: &mut Old, new: &mut Drawing, upto: u16, copy: bool) -> Option<()> {
    new.mark();
    if upto == u16::MAX && !copy && replace_moved(old, new) {
        return Some(());
    }
    let mut kept = Vec::with_capacity(old.d.prims.len());
    let mut again = Among::new(Some(&old.only));
    for i in 0..old.d.prims.len() {
        if !old.taken[i] && *old.d.stages.get(i)? < upto && old.keeps(i, &mut again)? {
            kept.push(i);
        }
    }
    let ours: Vec<usize> = (0..new.prims.len()).filter(|&j| new.stages[j] < upto).collect();
    let later: Vec<usize> = (0..new.prims.len()).filter(|&j| new.stages[j] >= upto).collect();
    // Every primitive drawn again is of a pass: a pass of one element each has its element.
    for &j in &ours {
        let (stage, drawer) = (new.stages[j], new.drawers[j]);
        if stage == 0 || (drawer.is_none() && !whole_pass(stage) && !matches!(stage, stage::BEHIND | stage::FRONT)) {
            return None;
        }
    }
    let key_a = |i: usize| order(old.d.stages[i], old.d.owners[i], old.d.drawers[i]);
    let key_b = |j: usize| order(new.stages[j], new.owners[j], new.drawers[j]);
    // Both in order already: the whole draw's order is the passes' and the elements' in each.
    let sorted = |keys: Vec<(bool, bool, u16, Option<Id>)>| keys.windows(2).all(|w| w[0] <= w[1]);
    if !sorted(kept.iter().map(|&i| key_a(i)).collect()) || !sorted(ours.iter().map(|&j| key_b(j)).collect()) {
        return None;
    }
    let mut picks: Vec<(bool, usize)> = Vec::with_capacity(kept.len() + ours.len());
    let (mut i, mut j) = (0, 0);
    while i < kept.len() || j < ours.len() {
        let from_old = match (kept.get(i), ours.get(j)) {
            (Some(&x), Some(&y)) => key_a(x) <= key_b(y),
            (Some(_), None) => true,
            (None, _) => false,
        };
        if from_old {
            picks.push((true, kept[i]));
            i += 1;
        } else {
            picks.push((false, ours[j]));
            j += 1;
        }
    }
    picks.extend(later.into_iter().map(|j| (false, j)));
    let subs_new = new.take_subs();
    let n = picks.len();
    let mut prims_new: Vec<Option<Prim>> = std::mem::take(&mut new.prims).into_iter().map(Some).collect();
    let (owners_new, parts_new, pens_new) =
        (std::mem::take(&mut new.owners), std::mem::take(&mut new.parts), std::mem::take(&mut new.pens));
    let (stages_new, drawers_new) = (std::mem::take(&mut new.stages), std::mem::take(&mut new.drawers));
    new.prims.reserve(n);
    new.owners.reserve(n);
    new.parts.reserve(n);
    new.pens.reserve(n);
    new.subs.reserve(n);
    new.stages.reserve(n);
    new.drawers.reserve(n);
    for (from_old, k) in picks {
        if from_old {
            old.taken[k] = true;
            let prim = old.d.prims.get_mut(k)?;
            new.prims.push(if copy {
                prim.clone()
            } else {
                std::mem::replace(prim, Prim::Line { pts: Vec::new(), width: 0.0, color: Rgb(0, 0, 0), dash: None, closed: false })
            });
            new.owners.push(old.d.owners[k]);
            new.parts.push(old.d.parts[k]);
            new.pens.push(old.d.pens[k]);
            new.subs.push(old.subs.get(k).copied().flatten());
            new.stages.push(old.d.stages[k]);
            new.drawers.push(old.d.drawers[k]);
        } else {
            new.prims.push(prims_new.get_mut(k)?.take()?);
            new.owners.push(owners_new[k]);
            new.parts.push(parts_new[k]);
            new.pens.push(pens_new[k]);
            new.subs.push(subs_new.get(k).copied().flatten());
            new.stages.push(stages_new[k]);
            new.drawers.push(drawers_new[k]);
        }
    }
    Some(())
}

/// `old`'s primitives but those drawn again, and `new`'s, each in its place; none where a primitive isn't of the pass and element it
/// should be.
fn merge(mut old: Old, old_raw: Raw, new: Raw) -> Option<Raw> {
    let only = &old.only;
    let Raw { underlay, outlines: _, edges: old_edges, rooms, coloured, .. } = old_raw;
    let Raw { d: mut b, underlay: new_underlay, outlines, edges: new_edges, rooms: new_rooms, coloured: new_coloured, elements, .. } = new;
    let mut edges: Vec<(Id, Vec<Vec<P2>>)> = old_edges.into_iter().filter(|(id, _)| !only.contains(id)).collect();
    edges.extend(new_edges.into_iter().filter(|(id, _)| only.contains(id)));
    edges.sort_by_key(|(id, _)| *id);
    let underlay = underlay.into_iter().filter(|id| !only.contains(id)).chain(new_underlay).collect();
    let rooms = rooms.into_iter().filter(|(id, _)| !only.contains(id)).chain(new_rooms).collect();
    let coloured = coloured.into_iter().filter(|id| !only.contains(id)).chain(new_coloured).collect();
    splice(&mut old, &mut b, u16::MAX, false)?;
    b.window_bound |= old.d.window_bound;
    if old.keep_union {
        b.on_top = old.d.on_top;
        b.apertures = old.d.apertures;
    }
    b.dimension_labels.extend(old.d.dimension_labels.into_iter().filter(|label| !old.only.contains(&label.owner)));
    b.dimension_labels.sort_by_key(|label| (label.owner, label.segment));
    if !old.under {
        b.pictured = old.d.pictured;
    }
    let model_end = b.stages.iter().filter(|s| **s < stage::REGION).count();
    b.regions = regions::Layers::new(model_end, None);
    b.notes = Vec::new();
    b.stage = 0;
    b.drawer = None;
    Some(Raw { d: b, underlay, elements, outlines, edges, rooms, coloured, whole: false })
}

/// The first primitive where two drawings differ, in what it is or whose it is; none, the same.
#[cfg(any(test, feature = "oracles"))]
pub(crate) fn first_difference(a: &Drawing, b: &Drawing) -> Option<usize> {
    let n = a.prims.len().max(b.prims.len());
    (0..n).find(|&i| {
        let (Some(p), Some(q)) = (a.prims.get(i), b.prims.get(i)) else { return true };
        !p.same_as(q)
            || a.owners.get(i) != b.owners.get(i)
            || a.parts.get(i) != b.parts.get(i)
            || a.pens.get(i) != b.pens.get(i)
            || a.subs.get(i).copied().flatten() != b.subs.get(i).copied().flatten()
    })
}
