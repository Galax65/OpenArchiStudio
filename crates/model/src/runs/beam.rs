//! Beam contacts are solved from current axes. Only the order of explicitly
//! connected cross members is stored. A mitre in elevation depends on both
//! face planes, even when the reference axes have different heights.

use super::Geom;
use crate::geom;
use crate::geom::P2;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::model::TOL;
use crate::view3d::P3;
use crate::walls;
use crate::walls::Plane;

fn rectangular(m: &Model, id: Id) -> Option<(&crate::model::Run, &crate::model::RunType)> {
    let e @ Element::Beam(r) = m.elements.get(id)? else { return None };
    let t = m.run_type(e)?;
    (r.join && r.imported.is_none() && r.rise == 0. && !t.round && t.profile.is_none()).then_some((r, t))
}

/// A crossing with a specified through member. A free corner still takes
/// the normal plan mitre. Moving either axis away releases the contact.
pub(super) fn crossing(m: &Model, id: Id, leader: Id, index: Option<&walls::Index>) -> bool {
    let Some((r, t)) = rectangular(m, id) else { return false };
    if !r.contacts.contains(&m.guid(leader)) || !m.layers_join(index.map_or(0, |i| i.combination), id, leader) {
        return false;
    }
    let Some((s, u)) = rectangular(m, leader) else { return false };
    if !super::flat(r) || !super::flat(s) {
        return false;
    }
    let priority = |t: &crate::model::RunType| m.materials.get(&t.material).and_then(|v| v.building.as_ref()).map(|b| b.priority);
    if t.material != u.material && !matches!((priority(t), priority(u)), (Some(a), Some(b)) if a <= b) {
        return false;
    }
    let Some(p) = geom::line_intersection(r.start, r.end, s.start, s.end) else { return false };
    if geom::dist_to_segment(p, r.start, r.end) > TOL || geom::dist_to_segment(p, s.start, s.end) > TOL {
        return false;
    }
    let interior = |v: &crate::model::Run| p.dist(v.start).min(p.dist(v.end)) > TOL;
    (interior(r) || interior(s)) && super::overlapped(Geom::of(m, r, t).z_span(), Geom::of(m, s, u).z_span())
}

pub(crate) fn cutters(m: &Model, id: Id, index: Option<&walls::Index>) -> impl Iterator<Item = Geom> {
    m.elements.get(id).and_then(Element::run).into_iter().flat_map(|r| &r.contacts).filter_map(move |&guid| {
        let other = m.elements.id(guid)?;
        if !crossing(m, id, other, index) {
            return None;
        }
        m.run_geom(m.elements.get(other)?)
    })
}

/// A through cut leaving a single connected plan face, including a
/// partial-width notch. A split or a hole cannot be carried by a ring.
pub(super) fn plan(m: &Model, id: Id, g: &Geom, index: Option<&walls::Index>, mut ring: Vec<P2>) -> Vec<P2> {
    let (lo, hi) = g.z_span();
    for other in cutters(m, id, index) {
        let (a, b) = other.z_span();
        if a > lo + 1e-5 || b < hi - 1e-5 {
            continue;
        }
        let hole = other.footprint();
        let edges = geom::ring_edges(&ring).chain(geom::ring_edges(&hole)).collect::<Vec<_>>();
        let mut faces = geom::faces(&edges, 1e-5).into_iter().filter(|part| {
            if geom::area(part) <= 0. {
                return false;
            }
            let Some([a, b, c]) = geom::triangulate(part).first().copied() else { return false };
            let p = (part[a] + part[b] + part[c]) * (1. / 3.);
            geom::contains(&ring, p) && !geom::contains(&hole, p)
        });
        let face = faces.next().filter(|_| faces.next().is_none());
        drop(faces);
        if let Some(face) = face {
            ring = face;
        }
    }
    ring
}

/// Bottom and top stations for each end, in plan from the start.
pub(crate) struct Mitre {
    start: [f64; 2],
    end: [f64; 2],
}

pub(crate) fn mitre(m: &Model, id: Id, g: &Geom, index: Option<&walls::Index>) -> Option<Mitre> {
    let (_, t) = rectangular(m, id)?;
    if g.vertical() {
        return None;
    }
    let saved;
    let ix = match index {
        Some(i) => i,
        None => {
            saved = m.wall_index();
            &saved
        }
    };
    let (lo, hi) = g.z_span();
    let (_, bottom, top) = g.prism();
    let way = g.along();
    let len = g.plan_length();
    let meet = |p: P3, along: P2| {
        let at = P2(p[0], p[1]);
        let mut found = None;
        for other in ix.runs_near(at, lo, hi) {
            if other == id || !m.layers_join(ix.combination, id, other) {
                continue;
            }
            let Some((s, u)) = rectangular(m, other) else { continue };
            if t.material != u.material || (u.width - g.width).abs() > 0.01 {
                continue;
            }
            let h = Geom::of(m, s, u);
            let dir = if s.start.dist(at) <= 0.01 {
                h.along()
            } else if s.end.dist(at) <= 0.01 {
                h.along() * -1.
            } else {
                continue;
            };
            if (along + dir).length() > 1e-8 {
                continue;
            }
            let (_, under, over) = h.prism();
            let delta = (top.g - over.g).dot(way);
            if delta.abs() < 1e-8 {
                continue;
            }
            let low = (under.at(at) - bottom.at(at)) / delta;
            let high = (over.at(at) - top.at(at)) / delta;
            // Do not extend faces to remote intersections on almost
            // parallel members, or past the middle of a short span.
            let reach = g.depth.max(h.depth).min(len.min(h.plan_length()) * 0.5 - TOL);
            if low.abs().max(high.abs()) > reach {
                continue;
            }
            if super::joined_cap(m, id, along.dot(way) < 0., g, index).is_some()
                || super::joined_cap(m, other, dir.dot(h.along()) < 0., &h, index).is_some()
                || found.is_some()
            {
                return None;
            }
            found = Some([low, high]);
        }
        found
    };
    let start = meet(g.a, way);
    let end = meet(g.b, way * -1.);
    if start.is_none() && end.is_none() {
        return None;
    }
    Some(Mitre { start: start.unwrap_or([0.; 2]), end: end.unwrap_or([0.; 2]).map(|s| len + s) })
}

impl Mitre {
    fn ring(&self, g: &Geom, start: f64, end: f64) -> Vec<P2> {
        let way = g.along();
        let n = way.perp() * (g.width / 2.);
        let at = |s| P2(g.a[0], g.a[1]) + way * s;
        vec![at(start) - n, at(end) - n, at(end) + n, at(start) + n]
    }

    pub(crate) fn triangles(&self, g: &Geom) -> Vec<[P3; 3]> {
        let (_, under, over) = g.prism();
        let low = under.lift(&self.ring(g, self.start[0], self.end[0]));
        let high = over.lift(&self.ring(g, self.start[1], self.end[1]));
        let mut tris = Vec::with_capacity(12);
        let mut face = |a, b, c, d| tris.extend([[a, b, c], [c, d, a]]);
        face(low[3], low[2], low[1], low[0]);
        face(high[0], high[1], high[2], high[3]);
        for i in 0..4 {
            let j = (i + 1) % 4;
            face(low[i], low[j], high[j], high[i]);
        }
        tris
    }

    /// The same body as vertical prisms, for cutting a slab. The cap
    /// itself forms one boundary of the narrow strip at each end.
    pub(crate) fn seats(&self, g: &Geom) -> Vec<(Vec<P2>, Plane, Plane)> {
        let (_, under, over) = g.prism();
        let [a, b] = self.start;
        let [c, d] = self.end;
        let mut parts = vec![(self.ring(g, a.max(b), c.min(d)), under, over)];
        for (low, high, start) in [(a, b, true), (c, d, false)] {
            if (high - low).abs() <= 1e-7 {
                continue;
            }
            let way = g.along();
            let p = P2(g.a[0], g.a[1]) + way * low;
            let q = p + way * (high - low);
            let grad = way * ((over.at(q) - under.at(p)) / (high - low));
            let cap = Plane { z: under.at(p) - grad.dot(p), g: grad };
            let (lo, hi) = if (high > low) == start { (under, cap) } else { (cap, over) };
            parts.push((self.ring(g, low.min(high), low.max(high)), lo, hi));
        }
        parts
    }
}
