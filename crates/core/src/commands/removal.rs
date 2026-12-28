//! Delete, and what goes or is kept with what is deleted.

use super::*;

pub(super) fn delete(s: &mut Session, p: &Value) -> R {
    // A group goes with its members.
    let grouped = with_members_param(s, p)?;
    let p = grouped.as_ref().unwrap_or(p);
    // A room's own floor and ceiling go with it, unless they are to be kept: then they stay, ordinary ones.
    let with = with_finishes(s, p)?;
    let p = with.as_ref().unwrap_or(p);
    #[cfg(any(test, feature = "oracles"))]
    let twin = crate::oracles::held().then(|| s.clone());
    let sheets = s.model.sheets().len();
    let result = delete_indexed(s, p);
    #[cfg(any(test, feature = "oracles"))]
    if let Some(mut twin) = twin {
        let expected = delete_from_scratch(&mut twin, p);
        assert_eq!(result, expected, "indexed deletion returned a different reply");
        assert_eq!(s.model, twin.model, "indexed deletion left a different model");
    }
    if result.is_ok() && s.model.sheets().len() != sheets {
        crate::browser::layouts::renumber(s.model_mut());
    }
    result
}

/// `delete`'s params with the members of the groups among them added, when there are any.
pub(super) fn with_members_param(s: &Session, p: &Value) -> Result<Option<Value>, String> {
    let m = &s.model;
    let Ok(ids) = ids_param("delete", m, p) else { return Ok(None) };
    if crate::groups::commands::instances_in(m, &ids).is_empty() {
        return Ok(None);
    }
    let mut q = p.clone();
    q["ids"] = json!(crate::groups::with_members(m, &ids));
    if let Some(o) = q.as_object_mut() {
        o.remove("id");
    }
    Ok(Some(q))
}

/// Deletes elements `ids` as `delete` does, for the commands that delete on their way.
pub(crate) fn delete_ids(s: &mut Session, ids: &[Id]) -> Result<(), String> {
    delete_indexed(s, &json!({"ids": ids})).map(|_| ())
}

/// `delete`'s params with the floors and ceilings of the rooms among them added, when there are any and `keep_finishes`
/// isn't given.
pub(super) fn with_finishes(s: &Session, p: &Value) -> Result<Option<Value>, String> {
    let c = "delete";
    let keep = flag(c, p, "keep_finishes")?;
    let m = &s.model;
    let Ok(mut ids) = ids_param(c, m, p) else { return Ok(None) };
    let own: Vec<Id> = ids
        .iter()
        .filter_map(|id| match m.elements.get(*id) {
            Some(Element::Room(r)) => Some([r.floor, r.ceiling]),
            _ => None,
        })
        .flatten()
        .filter_map(|f| m.elements.id(f.connected()?))
        .filter(|id| !ids.contains(id))
        .collect();
    if own.is_empty() || keep {
        // (The key is `delete`'s own: what deletes is given the ids alone.)
        return Ok(keep.then(|| json!({"ids": ids})));
    }
    ids.extend(own);
    Ok(Some(json!({"ids": ids})))
}

/// Refused for the project's information, which a project keeps: emptied, it says nothing.
pub(super) fn deletable(c: &str, m: &Model, ids: &[Id]) -> Result<(), String> {
    match ids.iter().find(|id| matches!(m.elements.get(**id), Some(Element::ProjectInfo(_)))) {
        Some(id) => Err(bad(c, format!("{id} is the project's information, which a project keeps; empty its fields with `project_info`"))),
        None => Ok(()),
    }
}

pub(super) fn delete_indexed(s: &mut Session, p: &Value) -> R {
    let m = &s.model;
    let ids = ids_param("delete", m, p)?;
    deletable("delete", m, &ids)?;
    let lookup = m.lookup();
    let mut gone: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    let mut frontier = gone.clone();
    // Only referrers can be hosted by a deleted element. Keep the original cascade rules.
    while !frontier.is_empty() {
        let candidates: BTreeSet<Id> = frontier.iter().flat_map(|g| lookup.referrers(g)).collect();
        let mut next = BTreeSet::new();
        for id in candidates {
            let guid = m.guid(id);
            if gone.contains(&guid) {
                continue;
            }
            let hosted = match m.elements.get(id) {
                Some(Element::Wall(w)) => w.panel_of.is_some_and(|q| gone.contains(&q.host)),
                Some(Element::Door(o) | Element::Window(o)) => gone.contains(&o.host),
                Some(Element::Railing(r)) => r.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::Rebar(rb)) => rb.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::Component(cp)) => cp.host.is_some_and(|h| gone.contains(&h.host.guid())),
                Some(Element::PlanView(v)) => gone.contains(&v.level) || v.parent.is_some_and(|p| gone.contains(&p)),
                // A detail goes with its parent, as its callout does with it.
                Some(Element::DetailView(v)) => gone.contains(&v.parent),
                Some(Element::Tag(t)) => gone.contains(&t.host) || t.view.is_some_and(|v| gone.contains(&v)),
                Some(Element::Dimension(d)) => d.view.is_some_and(|v| gone.contains(&v)),
                Some(Element::Dimension3D(d)) => gone.contains(&d.view),
                Some(Element::Viewport(v)) => gone.contains(&v.sheet) || gone.contains(&v.view),
                Some(Element::Text(n)) => gone.contains(&n.view),
                Some(Element::Image(im)) => gone.contains(&im.level) || im.view.is_some_and(|g| gone.contains(&g)),
                Some(Element::Annotation(a)) => gone.contains(&a.view),
                Some(Element::NorthArrow(n)) => gone.contains(&n.view),
                Some(Element::DetailLine(l)) => gone.contains(&l.view),
                Some(Element::FilledRegion(r)) => gone.contains(&r.view),
                Some(Element::DetailGroup(g)) => gone.contains(&g.view),
                Some(Element::RepeatingDetail(r)) => gone.contains(&r.view),
                Some(Element::Spot(sp)) => gone.contains(&sp.view) || sp.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::CadImport(ci)) => ci.view.is_some_and(|v| gone.contains(&v)),
                // A board takes its circuits.
                Some(Element::Circuit(x)) => gone.contains(&x.panel),
                // And its panel schedules.
                Some(Element::PanelSchedule(v)) => gone.contains(&v.panel),
                // A member takes its detail.
                Some(Element::RebarDetail(v)) => gone.contains(&v.host),
                // A framing member goes with its system and its host; a system with its host.
                Some(Element::FramingMember(mb)) => {
                    mb.host.is_some_and(|h| gone.contains(&h)) || mb.system.is_some_and(|s| gone.contains(&s))
                }
                Some(Element::FramingSystem(sys)) => sys.host.is_some_and(|h| gone.contains(&h)),
                _ => false,
            };
            if hosted {
                next.insert(guid);
            }
        }
        gone.extend(&next);
        frontier = next;
    }
    let mut dimensions: BTreeSet<Id> =
        gone.iter().flat_map(|g| lookup.referrers(g)).filter(|id| matches!(m.elements.get(*id), Some(Element::Dimension(_)))).collect();
    let mut kept = Vec::new();
    while let Some(id) = dimensions.pop_first() {
        let guid = m.guid(id);
        let Some(Element::Dimension(d)) = m.elements.get(id) else { continue };
        if gone.contains(&guid) || !d.refs.iter().any(|r| gone.contains(&r.target())) {
            continue;
        }
        let mut d = d.clone();
        d.refs.retain(|r| !gone.contains(&r.target()));
        if d.refs.len() < 2 {
            gone.insert(guid);
            // The oracle visits dimensions once in id order; preserve that ordering even
            // when a dimension references another dimension that has just gone.
            dimensions.extend(
                lookup.referrers(&guid).filter(|other| *other > id && matches!(m.elements.get(*other), Some(Element::Dimension(_)))),
            );
        } else {
            kept.push((id, d));
        }
    }
    // What goes takes what is pinned with it: refuse, rather than delete what was locked.
    let pinned: Vec<Id> = gone.iter().filter(|g| m.pinned.contains(*g)).filter_map(|g| m.elements.id(*g)).collect();
    refuse_pinned("delete", m, &pinned, "delete")?;
    let mut deleted: Vec<Id> = gone.iter().filter_map(|g| m.elements.id(*g)).collect();
    deleted.sort_unstable();
    let removed_systems: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingSystem(_)))).collect();
    let removed_members: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingMember(_)))).collect();
    let ties: BTreeSet<Id> = gone
        .iter()
        .flat_map(|g| lookup.referrers(g))
        .filter(|id| match m.elements.get(*id) {
            Some(Element::Wall(w)) => {
                w.attach_top.is_some_and(|g| gone.contains(&g))
                    || w.attach_base.is_some_and(|g| gone.contains(&g))
                    || w.solid_cuts.iter().chain(&w.contacts).any(|g| gone.contains(g))
            }
            Some(Element::Column(col) | Element::StructuralColumn(col)) => {
                col.attach_top.is_some_and(|g| gone.contains(&g)) || col.attach_base.is_some_and(|g| gone.contains(&g))
            }
            Some(Element::Roof(r)) => r.join.is_some_and(|g| gone.contains(&g)),
            Some(Element::Shell(x)) => x.solid_cuts.iter().any(|g| gone.contains(g)),
            Some(Element::Morph(x)) => x.solid_cuts.iter().any(|g| gone.contains(g)),
            Some(Element::Beam(r)) => r.solid_cuts.iter().chain(&r.contacts).any(|g| gone.contains(g)),
            Some(Element::Floor(f)) => f.solid_cuts.iter().chain(&f.contacts).chain(&f.upward_cuts).any(|g| gone.contains(g)),
            // A railing loses the hosts that go, beyond the one it is made along.
            Some(Element::Railing(r)) => r.hosts.iter().any(|g| gone.contains(g)),
            Some(Element::Door(o) | Element::Window(o)) => o.sill_anchor.is_some_and(|a| gone.contains(&a.level)),
            // A 3D view whose work plane's level goes sketches on the lowest level again.
            Some(Element::View3D(v)) => v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l))),
            // A board supplied by one that goes is left without a supply.
            Some(Element::Component(c)) => {
                c.solid_cuts.iter().any(|g| gone.contains(g))
                    || c.panel.as_ref().and_then(|p| p.supply_from).is_some_and(|up| gone.contains(&up))
            }
            // A circuit loses the devices that go, and stays, a spare, when none is left.
            Some(Element::Circuit(x)) => x.devices.iter().any(|d| gone.contains(d)),
            // A framing system loses the members that go; a member gone directly leaves its system.
            Some(Element::FramingSystem(sys)) => sys.members.iter().any(|g| gone.contains(g)),
            _ => false,
        })
        .collect();
    let released: BTreeSet<Id> = gone
        .iter()
        .flat_map(|g| lookup.referrers(g))
        .filter(|id| !gone.contains(&m.guid(*id)))
        .filter(|id| m.elements.get(*id).is_some_and(|e| crate::scope_box::release(&mut e.clone(), &gone)))
        .collect();
    // Linework is not currently part of Element::refs; inspect the small view index as
    // well as graphics overrides, without mutably visiting every model element.
    let views: BTreeSet<Id> = lookup
        .levels()
        .chain(["planview", "section", "elevation", "detail", "view3d"].into_iter().flat_map(|cat| lookup.rare(cat)))
        .filter(|id| !gone.contains(&m.guid(*id)))
        .filter(|id| {
            let e = m.elements.get(*id);
            e.and_then(graphics::graphics_of_element)
                .is_some_and(|g| g.elements.keys().any(|id| gone.contains(id)) || g.linework.iter().any(|l| gone.contains(&l.element)))
                || e.and_then(crate::underlay::of_element).is_some_and(|u| gone.contains(&u.view))
        })
        .collect();
    // A plan whose view range is measured from a level that goes is measured from its own level, at the height it was.
    let rebased = crate::view_range::rebased(&s.model, &gone);
    let m = s.model_mut();
    m.pinned.retain(|g| !gone.contains(g));
    crate::solid_operations::retain(m, |g| !gone.contains(g));
    for id in &gone {
        m.elements.remove(id);
    }
    massing::forget(m, &gone);
    for id in views {
        if let Some(g) = m.elements.get_mut(id).and_then(graphics::graphics_mut) {
            g.elements.retain(|id, _| !gone.contains(id));
            g.linework.retain(|l| !gone.contains(&l.element));
        }
        // A view whose underlay's view goes shows none.
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::underlay::slot)
            && slot.as_ref().is_some_and(|u| gone.contains(&u.view))
        {
            *slot = None;
        }
    }
    for (id, r) in rebased {
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::view_range::of_mut) {
            *slot = r;
        }
    }
    for (id, d) in kept {
        m.elements.insert(id, Element::Dimension(d));
    }
    // What followed a scope box that goes keeps where it is; a box shown or hidden in a view that goes lists it no more.
    for id in released {
        if let Some(e) = m.elements.get_mut(id) {
            crate::scope_box::release(e, &gone);
        }
    }
    for id in ties {
        match m.elements.get_mut(id) {
            // The last host-relative sill already represents the same world height.
            Some(Element::Door(o) | Element::Window(o)) => o.sill_anchor = None,
            Some(Element::Beam(r)) => {
                r.solid_cuts.retain(|g| !gone.contains(g));
                r.contacts.retain(|g| !gone.contains(g));
            }
            Some(Element::Floor(f)) => {
                f.solid_cuts.retain(|g| !gone.contains(g));
                f.contacts.retain(|g| !gone.contains(g));
                f.upward_cuts.retain(|g| !gone.contains(g));
            }
            Some(Element::Wall(w)) => {
                w.solid_cuts.retain(|g| !gone.contains(g));
                w.contacts.retain(|g| !gone.contains(g));
                if w.attach_top.is_some_and(|g| gone.contains(&g)) {
                    w.trim_top = false;
                    w.attach_top = None;
                }
                if w.attach_base.is_some_and(|g| gone.contains(&g)) {
                    w.attach_base = None;
                }
            }
            Some(Element::Column(col) | Element::StructuralColumn(col)) => {
                if col.attach_top.is_some_and(|g| gone.contains(&g)) {
                    col.attach_top = None;
                }
                if col.attach_base.is_some_and(|g| gone.contains(&g)) {
                    col.attach_base = None;
                }
            }
            Some(Element::Roof(r)) if r.join.is_some_and(|g| gone.contains(&g)) => r.join = None,
            Some(Element::Shell(x)) => x.solid_cuts.retain(|g| !gone.contains(g)),
            Some(Element::Morph(x)) => x.solid_cuts.retain(|g| !gone.contains(g)),
            Some(Element::View3D(v)) if v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l))) => {
                v.work_plane = None
            }
            Some(Element::Component(c)) => {
                c.solid_cuts.retain(|g| !gone.contains(g));
                if let Some(p) = &mut c.panel
                    && p.supply_from.is_some_and(|up| gone.contains(&up))
                {
                    p.supply_from = None;
                }
            }
            Some(Element::Circuit(x)) => x.devices.retain(|d| !gone.contains(d)),
            // A system loses the members that go; a member gone directly leaves its system.
            Some(Element::FramingSystem(sys)) => sys.members.retain(|g| !gone.contains(g)),
            Some(Element::Railing(r)) => r.hosts.retain(|g| !gone.contains(g)),
            _ => {}
        }
    }
    Ok(json!({"deleted": deleted, "removed_systems": removed_systems, "removed_members": removed_members}))
}

#[cfg(any(test, feature = "oracles"))]
pub(super) fn delete_from_scratch(s: &mut Session, p: &Value) -> R {
    let c = "delete";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    deletable(c, m, &ids)?;
    let mut gone: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // What hangs on what goes, goes: a wall's doors and windows, and their tags.
    loop {
        let hosted: Vec<Guid> = m
            .elements
            .with_guids()
            .filter(|(_, id, e)| {
                !gone.contains(id)
                    && match e {
                        Element::Door(o) | Element::Window(o) => gone.contains(&o.host),
                        Element::Wall(w) => w.panel_of.is_some_and(|q| gone.contains(&q.host)),
                        Element::Railing(r) => r.host.is_some_and(|h| gone.contains(&h)),
                        Element::Rebar(rb) => rb.host.is_some_and(|h| gone.contains(&h)),
                        Element::Component(cp) => cp.host.is_some_and(|h| gone.contains(&h.host.guid())),
                        // A circuit hangs on its board.
                        Element::Circuit(x) => gone.contains(&x.panel),
                        // A panel schedule hangs on its board, as its viewports hang on it.
                        Element::PanelSchedule(v) => gone.contains(&v.panel),
                        // A reinforced member's detail hangs on it.
                        Element::RebarDetail(v) => gone.contains(&v.host),
                        // A framing member hangs on its system and its host; a system on its host.
                        Element::FramingMember(mb) => {
                            mb.host.is_some_and(|h| gone.contains(&h)) || mb.system.is_some_and(|s| gone.contains(&s))
                        }
                        Element::FramingSystem(sys) => sys.host.is_some_and(|h| gone.contains(&h)),
                        // A plan view goes with its level and its parent; what is annotated in a view goes with it.
                        Element::PlanView(v) => gone.contains(&v.level) || v.parent.is_some_and(|p| gone.contains(&p)),
                        // A detail goes with its parent.
                        Element::DetailView(v) => gone.contains(&v.parent),
                        Element::Tag(t) => gone.contains(&t.host) || t.view.is_some_and(|v| gone.contains(&v)),
                        Element::Dimension(d) => d.view.is_some_and(|v| gone.contains(&v)),
                        Element::Dimension3D(d) => gone.contains(&d.view),
                        Element::Viewport(v) => gone.contains(&v.sheet) || gone.contains(&v.view),
                        // Notes and spot elevations go with their view, spots with what they read.
                        Element::Text(n) => gone.contains(&n.view),
                        Element::Image(im) => gone.contains(&im.level) || im.view.is_some_and(|g| gone.contains(&g)),
                        Element::Annotation(a) => gone.contains(&a.view),
                        Element::NorthArrow(n) => gone.contains(&n.view),
                        Element::DetailLine(l) => gone.contains(&l.view),
                        Element::FilledRegion(r) => gone.contains(&r.view),
                        Element::DetailGroup(g) => gone.contains(&g.view),
                        Element::RepeatingDetail(r) => gone.contains(&r.view),
                        Element::Spot(sp) => gone.contains(&sp.view) || sp.host.is_some_and(|h| gone.contains(&h)),
                        // An import in one view only goes with it.
                        Element::CadImport(ci) => ci.view.is_some_and(|v| gone.contains(&v)),
                        _ => false,
                    }
            })
            .map(|(_, id, _)| id)
            .collect();
        if hosted.is_empty() {
            break;
        }
        gone.extend(hosted);
    }
    // A dimension loses the references that go; left with fewer than two, it goes too.
    let mut kept = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Dimension(d) = e
            && !gone.contains(&guid)
            && d.refs.iter().any(|r| gone.contains(&r.target()))
        {
            let mut d = d.clone();
            d.refs.retain(|r| !gone.contains(&r.target()));
            if d.refs.len() < 2 {
                gone.insert(guid);
            } else {
                kept.push((id, d));
            }
        }
    }
    let pinned: Vec<Id> = gone.iter().filter(|g| m.pinned.contains(*g)).filter_map(|g| m.elements.id(*g)).collect();
    refuse_pinned(c, m, &pinned, "delete")?;
    // A circuit loses the devices that go, and stays, a spare, when none is left.
    let mut emptied = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Circuit(x) = e
            && !gone.contains(&guid)
            && x.devices.iter().any(|d| gone.contains(d))
        {
            let mut x = x.clone();
            x.devices.retain(|d| !gone.contains(d));
            emptied.push((id, x));
        }
    }
    // A board that was supplied by one that goes is left without a supply, with the rest of its data.
    let mut unfed = Vec::new();
    for (id, guid, e) in m.elements.with_guids() {
        if let Element::Component(c) = e
            && !gone.contains(&guid)
            && c.panel.as_ref().and_then(|p| p.supply_from).is_some_and(|up| gone.contains(&up))
        {
            let mut c = c.clone();
            if let Some(p) = &mut c.panel {
                p.supply_from = None;
            }
            unfed.push((id, c));
        }
    }
    let deleted: Vec<Id> = m.elements.with_guids().filter(|(_, g, _)| gone.contains(g)).map(|(id, ..)| id).collect();
    let removed_systems: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingSystem(_)))).collect();
    let removed_members: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingMember(_)))).collect();
    // A plan whose view range is measured from a level that goes is measured from its own level, at the height it was.
    let rebased = crate::view_range::rebased(&s.model, &gone);
    let m = s.model_mut();
    m.pinned.retain(|g| !gone.contains(g));
    crate::solid_operations::retain(m, |g| !gone.contains(g));
    // A 3D view whose work plane's level goes sketches on the lowest level again.
    for e in m.elements.values_mut() {
        if let Element::Door(o) | Element::Window(o) = e
            && o.sill_anchor.is_some_and(|a| gone.contains(&a.level))
        {
            o.sill_anchor = None;
        }
        if let Element::View3D(v) = e
            && v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l)))
        {
            v.work_plane = None;
        }
    }
    for id in &gone {
        m.elements.remove(id);
    }
    for (id, c) in unfed {
        m.elements.insert(id, Element::Component(c));
    }
    for (id, x) in emptied {
        m.elements.insert(id, Element::Circuit(x));
    }
    // What was made from a mass that goes is ordinary from then on.
    massing::forget_from_scratch(m, &gone);
    // No view keeps an override for what isn't there.
    for g in m.elements.values_mut().filter_map(graphics::graphics_mut) {
        g.elements.retain(|id, _| !gone.contains(id));
        g.linework.retain(|l| !gone.contains(&l.element));
    }
    for slot in m.elements.values_mut().filter_map(crate::underlay::slot) {
        if slot.as_ref().is_some_and(|u| gone.contains(&u.view)) {
            *slot = None;
        }
    }
    let released: Vec<Id> =
        m.elements.iter().filter(|(_, e)| crate::scope_box::release(&mut (*e).clone(), &gone)).map(|(id, _)| *id).collect();
    for id in released {
        if let Some(e) = m.elements.get_mut(id) {
            crate::scope_box::release(e, &gone);
        }
    }
    for (id, r) in rebased {
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::view_range::of_mut) {
            *slot = r;
        }
    }
    for (id, d) in kept {
        m.elements.insert(id, Element::Dimension(d));
    }
    // Walls attached to a roof or a floor that goes come loose, and roofs running into one end nowhere.
    for e in m.elements.values_mut() {
        let ties = match e {
            Element::Wall(w) => {
                w.solid_cuts.retain(|g| !gone.contains(g));
                w.contacts.retain(|g| !gone.contains(g));
                if w.attach_top.is_some_and(|g| gone.contains(&g)) {
                    w.trim_top = false;
                }
                vec![&mut w.attach_top, &mut w.attach_base]
            }
            Element::Column(col) | Element::StructuralColumn(col) => vec![&mut col.attach_top, &mut col.attach_base],
            Element::Roof(r) => vec![&mut r.join],
            Element::Shell(x) => {
                x.solid_cuts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            Element::Morph(x) => {
                x.solid_cuts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            Element::Component(c) => {
                c.solid_cuts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            Element::Beam(r) => {
                r.solid_cuts.retain(|g| !gone.contains(g));
                r.contacts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            Element::Floor(f) => {
                f.solid_cuts.retain(|g| !gone.contains(g));
                f.contacts.retain(|g| !gone.contains(g));
                f.upward_cuts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            Element::Railing(r) => {
                r.hosts.retain(|g| !gone.contains(g));
                Vec::new()
            }
            _ => Vec::new(),
        };
        for at in ties {
            if at.is_some_and(|a| gone.contains(&a)) {
                *at = None;
            }
        }
    }
    // A system loses the members that go; a member gone directly leaves its system.
    for e in m.elements.values_mut() {
        if let Element::FramingSystem(sys) = e {
            sys.members.retain(|g| !gone.contains(g));
        }
    }
    Ok(json!({"deleted": deleted, "removed_systems": removed_systems, "removed_members": removed_members}))
}
