//! At the spring of a skewed barrel vault a corner can fall beyond the
//! last panel. The nominal height there would leave a detached post atop
//! the supporting wall. Only discard it when the two solids meet along
//! the spring line alone, with no shared vertical face.
use super::{Element, Id, Index, Model, P2, Plane, Prism, Wall, contact, faces, has_inserts};
use crate::geom::{area, contains, dist_to_segment, ring_edges};
use crate::shells::{Shell, Sweep};

const EPS: f64 = 0.001;

fn barrel(shell: &Shell) -> Option<(f64, f64)> {
    let Sweep::Extruded { along } = shell.sweep else { return None };
    let [a, b] = shell.profile.points.as_slice() else { return None };
    let [turn] = shell.profile.arcs.as_slice() else { return None };
    if turn.abs() < EPS
        || (a.1 - b.1).abs() > EPS
        || along[2].abs() > EPS
        || shell.tilt != 0.
        || shell.roll != 0.
        || !shell.holes.is_empty()
        || shell.outline.is_some()
        || !shell.solid_cuts.is_empty()
    {
        return None;
    }
    Some((a.1, turn * (a.0 - b.0).signum()))
}

/// Beyond a half turn, part of the inner skin can face upwards again.
/// An upward normal alone cannot make it a trim surface. Only omit a
/// panel when one strictly higher convex panel covers its entire plan.
/// The shell itself keeps both faces, including any visible overhang.
pub(super) fn exposed_panels(shell: &Shell, panels: &mut Vec<(Vec<P2>, Plane)>) {
    let Some((_, turn)) = barrel(shell) else { return };
    if turn <= 180. {
        return;
    }
    for i in (0..panels.len()).rev() {
        let (part, plane) = &panels[i];
        let covered = panels.iter().any(|(face, above)| {
            part.iter().all(|&q| {
                above.at(q) > plane.at(q) + EPS && (contains(face, q) || ring_edges(face).any(|(a, b)| dist_to_segment(q, a, b) <= 1e-6))
            })
        });
        if covered {
            panels.remove(i);
        }
    }
}

fn spring(m: &Model, id: Id, w: &Wall, index: Option<&Index>) -> Option<f64> {
    let Element::Shell(shell) = m.elements.get(w.attach_top?)? else { return None };
    let (rise, _) = barrel(shell)?;
    if w.takeoff_order.is_none()
        || w.arc != 0.
        || w.slant != 0.
        || !w.profile.is_empty()
        || !w.plan_profile.is_empty()
        || w.attach_base.is_some()
        || !w.solid_cuts.is_empty()
        || !w.top_cuts.is_empty()
        || has_inserts(m, m.guid(id))
    {
        return None;
    }
    let z = m.elevation(shell.level) + shell.offset + rise;
    let mut supports = w.contacts.iter().filter_map(|&g| m.wall(g).map(|other| (g, other)));
    let (g, other) = supports.next()?;
    if supports.next().is_some()
        || other.type_name != w.type_name
        || other.location != w.location
        || other.reference_offset != w.reference_offset
        || !other.plan_profile.is_empty()
        || other.start.dist(w.start) > EPS
        || other.end.dist(w.end) > EPS
        || (m.own_base(other) - m.own_base(w)).abs() > EPS
        || (m.own_top(other) - z).abs() > EPS
        || !m.can_cut_wall(g)
        || !contact(m, id, g, index)?
        || has_inserts(m, g)
    {
        return None;
    }
    Some(z)
}

pub(super) fn trim(m: &Model, id: Id, w: &Wall, parts: &mut Vec<Prism>, index: Option<&Index>) {
    let Some(z) = spring(m, id, w, index) else { return };
    let top = m.own_top(w);
    let axis = w.axis();
    let (ext, int) = faces(m, w);
    let floor = |p: &Prism| p.section_skin.is_none() && p.bottom.g == P2(0., 0.) && (p.bottom.z - z).abs() <= EPS;
    // A spring runs from the inside of the end cap to the inside of
    // one long side. Together with their common corner this bounds a
    // triangle. Find it on the vault, irrespective of how clipping
    // subdivided the adjacent post.
    let length = axis.length();
    let across = |a: P2, b: P2| {
        let (s, u) = axis.station(a);
        let (t, v) = axis.station(b);
        ((s.abs() <= EPS || (s - length).abs() <= EPS)
            && u > int + EPS
            && u < ext - EPS
            && t > EPS
            && t < length - EPS
            && ((v - int).abs() <= EPS || (v - ext).abs() <= EPS))
            .then(|| [a, b, axis.at(s, v)])
    };
    let triangle = {
        let mut corners = parts.iter().filter(|p| floor(p) && p.top.g != P2(0., 0.)).flat_map(|p| {
            ring_edges(&p.ring).filter_map(move |(a, b)| {
                if (p.top.at(a) - z).abs() > EPS || (p.top.at(b) - z).abs() > EPS {
                    return None;
                }
                across(a, b).or_else(|| across(b, a))
            })
        });
        let (Some(single), None) = (corners.next(), corners.next()) else { return };
        single
    };
    let inside = |&q: &P2| contains(&triangle, q) || ring_edges(&triangle).any(|(a, b)| dist_to_segment(q, a, b) <= EPS);
    let post = |p: &Prism| floor(p) && p.top.g == P2(0., 0.) && (p.top.z - top).abs() <= EPS && p.ring.iter().all(inside);
    let expected = area(&triangle).abs();
    let covered = parts.iter().filter(|p| post(p)).map(|p| area(&p.ring).abs()).sum::<f64>();
    if expected > EPS && (covered - expected).abs() <= expected * 1e-8 + EPS * EPS {
        parts.retain(|p| !post(p));
    }
}
