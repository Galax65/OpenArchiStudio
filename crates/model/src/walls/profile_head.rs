//! A return entering a polygonal wall from the storey above. The return
//! and the parallel run meet on one face, sharing the thickness only over
//! the height of the return. The run continues intact below that joint.

use super::{
    Element, Guid, Id, Index, Location, Model, P2, Wall, contact, cutter, footprint, has_inserts, hole, opening_cuts, openings_of, plan_box,
};
use std::collections::BTreeSet;

const EPS: f64 = 0.001;

/// Outlines may carry intermediate vertices left by earlier joins. Check
/// every edge, since a bounding box alone would accept a notch or bevel.
fn rectangle(w: &Wall, origin: P2, along: P2, normal: P2) -> Option<[f64; 4]> {
    let points: Vec<_> = footprint(w)
        .into_iter()
        .map(|p| {
            let v = p - origin;
            P2(v.dot(along), v.dot(normal))
        })
        .collect();
    let bounds @ [x, y, a, b] = plan_box(points.iter().copied())?;
    crate::geom::ring_edges(&points)
        .all(|(p, q)| {
            [x, a].iter().any(|&v| (p.0 - v).abs() <= EPS && (q.0 - v).abs() <= EPS)
                || [y, b].iter().any(|&v| (p.1 - v).abs() <= EPS && (q.1 - v).abs() <= EPS)
        })
        .then_some(bounds)
}

fn band(m: &Model, run: Guid, panel: Guid, head: Guid) -> Option<(Vec<P2>, f64, f64)> {
    let (a, b, c) = (m.wall(run)?, m.wall(panel)?, m.wall(head)?);
    let [g, i] = a.takeoff_order?;
    let [h, j] = b.takeoff_order?;
    if g != h
        || i <= j
        || a.level != b.level
        || !a.join
        || !a.plan_profile.is_empty()
        || b.plan_profile.is_empty()
        || c.plan_profile.is_empty()
        || b.type_name != c.type_name
        || a.location != Location::ExteriorFinish
        || a.reference_offset != 0.
        || !c.contacts.is_empty()
        || !a.contacts.is_empty()
        || [a, b, c].iter().any(|w| !w.solid_cuts.is_empty() || w.trim_top || w.panel_of.is_some())
        || !m.can_cut_wall(panel)
        || !m.can_cut_wall(head)
    {
        return None;
    }
    let [outer] = m.type_layers("wall", &b.type_name) else { return None };
    let [strip] = m.type_layers("wall", &a.type_name) else { return None };
    if outer.material != strip.material || m.materials.get(&outer.material)?.building.is_none() {
        return None;
    }
    let (ring, base, hi) = cutter(m, run)?;
    let lo = m.own_base(c);
    if (base - m.own_base(b)).abs() > EPS
        || lo <= base + EPS
        || hi <= lo + EPS
        || m.own_top(c) < hi - EPS
        || m.own_top(c) > m.own_top(b) + EPS
    {
        return None;
    }
    // At the common end the run straddles the long wall along one side,
    // the narrower head enters it from the other. Both stop inside it.
    let axis = (a.end - a.start).unit();
    let point = |p: P2| p.dist(c.start) <= EPS || p.dist(c.end) <= EPS;
    let (origin, along) = if point(a.start) {
        (a.start, axis)
    } else if point(a.end) {
        (a.end, axis * -1.)
    } else {
        return None;
    };
    let [s, t, x, y] = rectangle(b, origin, along, axis.perp())?;
    let [u, v, width, depth] = rectangle(c, origin, along, axis.perp())?;
    let length = a.start.dist(a.end);
    if s.abs() > EPS
        || u.abs() > EPS
        || v.abs() > EPS
        || x < length - EPS
        || width >= length - EPS
        || t >= -EPS
        || t <= -m.thickness(a) + EPS
        || y <= EPS
        || y >= depth - EPS
    {
        return None;
    }
    Some((ring, lo, hi))
}

/// For a directed three-wall node whose two constituent pairs agree.
pub fn covers_profile_head(m: &Model, run: Guid, panel: Guid, head: Guid) -> bool {
    m.wall(panel).is_some_and(|w| w.contacts.is_empty()) && band(m, run, panel, head).is_some() && !has_inserts(m, head)
}

pub(super) fn seat(m: &Model, id: Id, w: &Wall, nearby: &BTreeSet<Id>, index: Option<&Index>) -> Option<(Vec<P2>, f64, f64)> {
    let &[head] = w.contacts.as_slice() else { return None };
    if w.plan_profile.is_empty() || m.wall(head).is_none() || !contact(m, id, head, index)? || has_inserts(m, head) {
        return None;
    }
    let mut runs = nearby.iter().filter_map(|&other| {
        let run = m.guid(other);
        let band = band(m, run, m.guid(id), head)?;
        (contact(m, id, run, index)? && contact(m, other, head, index)?).then_some((other, band))
    });
    let (other, band) = runs.next()?;
    if runs.next().is_some() {
        return None;
    }
    // Never cut through an opening raised into the seat. The centre
    // and sill alone are not sufficient for an arched or shaped void.
    let run = m.wall(other)?;
    let lo = band.1;
    for e in openings_of(m, other, index) {
        if let Element::Door(o) | Element::Window(o) = e
            && hole(m, run, e, o)?.top > lo + EPS
        {
            return None;
        }
    }
    if opening_cuts(m, other, index).iter().flatten().flatten().any(|p| p[2] > lo + EPS) {
        return None;
    }
    Some(band)
}
