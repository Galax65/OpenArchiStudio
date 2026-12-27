//! A centred return and a low run meet on the axis of a wider wall.
//! The wider wall has its own, distinct, corner just beyond this node.
//! Resolve the two reference-line junctions separately for takeoff.

use super::{Arm, MeasuredEnd, Plane, Prism, has_inserts, subtract_prism};
use crate::geom::{self, P2};
use crate::model::{Id, Location, Model, TOL, Wall};

const EPS: f64 = 0.001;

fn point(w: &Wall, end: bool) -> P2 {
    if end { w.end } else { w.start }
}

fn tip(w: &Wall, p: P2) -> Option<bool> {
    if p.dist(w.start) <= EPS {
        Some(false)
    } else if p.dist(w.end) <= EPS {
        Some(true)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Joint {
    branch: Id,
    end: bool,
    outside: P2,
    reach: f64,
}

pub(super) fn measured(m: &Model, id: Id, end: bool, arms: &[Arm], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    let w = m.wall(id)?;
    let at = point(w, end);
    let width = m.thickness(w);
    let widest = arms.iter().map(|a| a.thick).fold(width, f64::max);
    // At the wider wall's end find the return whose reference line
    // actually ends on this axis, rather than a nearby parallel run.
    let pin = if widest > width + TOL {
        at
    } else {
        let mut tips = arms.iter().filter_map(|a| {
            if a.mine || a.through || a.thick + TOL >= width {
                return None;
            }
            let p = point(m.wall(a.id)?, a.at_end);
            (p.dist(at) > TOL && p.dist(at) < (width - a.thick) * 0.5 && geom::dist_to_segment(p, w.start, w.end) <= EPS).then_some(p)
        });
        let p = tips.next()?;
        if tips.next().is_some() {
            return None;
        }
        p
    };
    let base = m.base_z(w);
    let near: Vec<_> = m
        .lookup()
        .walls_near_at(&[([pin.0, pin.1, pin.0, pin.1], base, m.top_z(w))], widest)
        .into_iter()
        .filter_map(|k| {
            let o = m.wall(k)?;
            (o.join && m.base_z(o) <= base + EPS && m.top_z(o) > base + EPS && (k == id || m.layers_join(0, id, k))).then_some((k, o))
        })
        .collect();
    let participants = |p| near.iter().copied().filter(move |(_, o)| geom::dist_to_segment(p, o.start, o.end) <= TOL).collect::<Vec<_>>();
    let mut node = participants(pin);
    node.sort_by_key(|(_, o)| o.takeoff_order);
    let &[(branch, a), (run, b), (through, c)] = node.as_slice() else {
        return None;
    };
    let (a_end, b_end) = (tip(a, pin)?, tip(b, pin)?);
    let (half, reach) = (m.thickness(a) * 0.5, m.thickness(c) * 0.5);
    let c_end = pin.dist(c.end) < pin.dist(c.start);
    let corner = point(c, c_end);
    let along = (point(b, !b_end) - pin).unit();
    let into = (pin - point(a, !a_end)).unit();
    let (s, across) = c.axis().station(point(b, !b_end));
    if a.type_name != b.type_name
        || (m.top_z(a) - m.top_z(b)).abs() > EPS
        || m.top_z(c) <= m.top_z(b) + TOL
        || !(a.takeoff_order? < b.takeoff_order? && b.takeoff_order? < c.takeoff_order?)
        || (pin - corner).dot(along) <= TOL
        || pin.dist(corner) + half >= reach - EPS
        || geom::dist_to_segment(pin, c.start, c.end) > EPS
        || along.dot(into).abs() > 1e-8
        || across.abs() > EPS
        || s < 0.
        || s > c.start.dist(c.end)
    {
        return None;
    }
    let outer = participants(corner);
    let [_, _] = outer.as_slice() else {
        return None;
    };
    let &(peer, d) = outer.iter().find(|(k, _)| *k != through)?;
    let d_end = tip(d, corner)?;
    // The wider return continues on the same side as the narrow one.
    if c.type_name != d.type_name
        || (m.top_z(c) - m.top_z(d)).abs() > EPS
        || c.takeoff_order == d.takeoff_order
        || (point(d, !d_end) - corner).unit().dot(into) > -1. + 1e-10
    {
        return None;
    }
    let [skin] = m.type_layers("wall", &w.type_name) else {
        return None;
    };
    for (k, o) in [(branch, a), (run, b), (through, c), (peer, d)] {
        let [material] = m.type_layers("wall", &o.type_name) else {
            return None;
        };
        if !plain(o)
            || o.location != Location::Centre
            || o.level != w.level
            || (m.base_z(o) - base).abs() > EPS
            || o.takeoff_order?[0] != w.takeoff_order?[0]
            || material.material != skin.material
            || o.start.dist(o.end) <= 2. * reach + TOL
            || !o.contacts.is_empty()
            || !o.solid_cuts.is_empty()
            || has_inserts(m, m.guid(k))
        {
            return None;
        }
    }
    let joint = Joint { branch, end: a_end, outside: along * -1., reach };
    if id == branch && end == a_end {
        Some(MeasuredEnd::Lap { inset: half, joint })
    } else if id == run && end == b_end {
        Some(MeasuredEnd::new(m, w, 0.))
    } else if id == through && end == c_end {
        // The higher-priority arm owns the whole square at the outer
        // corner. Only a through end can overlap the narrow return.
        Some(if c.takeoff_order < d.takeoff_order { MeasuredEnd::Lap { inset: -reach, joint } } else { MeasuredEnd::new(m, d, reach) })
    } else {
        None
    }
}

impl Joint {
    pub(super) fn apply(self, m: &Model, id: Id, mut parts: Vec<Prism>) -> Vec<Prism> {
        let Some(w) = m.wall(self.branch) else {
            return parts;
        };
        let pin = point(w, self.end);
        let dir = (pin - point(w, !self.end)).unit();
        let half = m.thickness(w) * 0.5;
        let (bottom, top) = (Plane::flat(m.base_z(w)), Plane::flat(m.top_z(w)));
        let rect = |a, b, c, d| {
            let p = |x: f64, y: f64| pin + self.outside * x + dir * y;
            let mut ring = vec![p(a, c), p(b, c), p(b, d), p(a, d)];
            if geom::area(&ring) < 0. {
                ring.reverse();
            }
            ring
        };
        // The inside half stops at the near face of the short run. Only
        // the outside half continues to the far face of the wider wall.
        let ring = rect(0., half, -half, self.reach);
        if id == self.branch {
            parts.push(Prism { ring, bottom, top, curve: None, section_skin: None });
            parts
        } else {
            // Subtract the same two portions at the branch's actual height.
            let entry = rect(-half, half, -self.reach, -half);
            let parts = subtract_prism(parts, &entry, bottom, top);
            subtract_prism(parts, &ring, bottom, top)
        }
    }
}
