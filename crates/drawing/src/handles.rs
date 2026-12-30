//! The handles a selected building element has in a 3D view, as a section box's faces have theirs: the wall's two ends, an arrow on
//! its top and one under its base; a column's place, and its two arrows; a scope box's arrow out of each of its six faces, which
//! pushes or pulls that face; an extruded shell's arrow out of each of its two ends, and the end of a revolved one's turn. Where each stands, what a drag to a new place is as a
//! command, and how the element would stand meanwhile are here, for any front end; a top or a base attached to a roof or a floor
//! follows that and has no arrow. Heights land on a level within reach ([`settled`]).

use crate::geom::{self, P2};
use crate::model::Column;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::model::Wall;
use crate::view3d::P3;
use crate::walls;
pub use openarchistudio_model::handles::*;
use serde_json::Value;
use serde_json::json;

/// Which way handle `h` of element `id` points, a unit vector, where it is an arrow: up from a top, down from a base, out of a
/// scope box's side. None for a handle that is a point.
pub fn arrow(m: &Model, id: Id, h: Handle) -> Option<P3> {
    match (h, m.elements.get(id)?) {
        (Handle::Top, _) => Some([0.0, 0.0, 1.0]),
        (Handle::Base, _) => Some([0.0, 0.0, -1.0]),
        (Handle::Face(k), Element::ScopeBox(b)) => {
            let n = b.outline.len();
            let (a, q) = (*b.outline.get(k)?, b.outline[(k + 1) % n]);
            let out = (q - a).unit().perp() * -1.0;
            Some([out.0, out.1, 0.0])
        }
        (Handle::Face(k), Element::Shell(s)) => {
            let way = s.level_way(m)? * if k == 0 { -1.0 } else { 1.0 };
            Some([way.0, way.1, 0.0])
        }
        _ => None,
    }
}

/// The handles of element `id`, each where it stands. None for what has none, and for an attached top's or base's arrow.
pub fn of(m: &Model, id: Id) -> Vec<(Handle, P3)> {
    match m.elements.get(id) {
        Some(Element::Wall(w)) => wall_handles(m, w),
        Some(Element::Floor(f)) => floor_grip(m, f).map(|p| vec![(Handle::Top, p)]).unwrap_or_default(),
        Some(e @ Element::Beam(_)) => {
            m.run_geom(e).map(|g| vec![(Handle::Start, g.a), (Handle::End, g.b), (Handle::Top, g.centre_point(0.5))]).unwrap_or_default()
        }
        Some(e @ (Element::Column(c) | Element::StructuralColumn(c))) => column_handles(m, e, c),
        Some(Element::ScopeBox(b)) => box_handles(b),
        Some(Element::Shell(s)) => s.ends(m),
        _ => Vec::new(),
    }
}

/// Keep the vertical grip away from contour nodes. A centroid may lie in a hole
/// or outside a concave floor, so use the longest edge in that case.
fn floor_grip(m: &Model, f: &crate::model::Floor) -> Option<P3> {
    let mut q = geom::centroid(&f.boundary);
    if !geom::contains(&f.boundary, q) || f.openings.iter().any(|ring| geom::contains(ring, q)) {
        let (a, b) = geom::ring_edges(&f.boundary).max_by(|(a, b), (c, d)| a.dist(*b).total_cmp(&c.dist(*d)))?;
        q = (a + b) * 0.5;
    }
    Some([q.0, q.1, m.floor_top(f).at(q) + m.shape_height(f, q)])
}

/// A scope box's arrows: one at the middle of each side, then at the middle of its top and of its bottom.
fn box_handles(b: &crate::scope_box::ScopeBox) -> Vec<(Handle, P3)> {
    let (n, mid, half) = (b.outline.len(), b.middle(), (b.bottom + b.top) / 2.0);
    let sides = (0..n).map(|k| {
        let q = (b.outline[k] + b.outline[(k + 1) % n]) * 0.5;
        (Handle::Face(k), [q.0, q.1, half])
    });
    sides.chain([(Handle::Top, [mid.0, mid.1, b.top]), (Handle::Base, [mid.0, mid.1, b.bottom])]).collect()
}

fn wall_handles(m: &Model, w: &Wall) -> Vec<(Handle, P3)> {
    let axis = w.axis();
    let (ext, int) = walls::faces(m, w);
    let (mid, long) = ((ext + int) / 2.0, axis.length());
    let on = |s: f64, z: f64| {
        let q = axis.at(s, mid);
        [q.0, q.1, z]
    };
    // Its ends where Revit has them, at its base on its location line.
    let end = |s: f64| {
        let q = axis.at(s, 0.0);
        [q.0, q.1, walls::base_at(m, w, s)]
    };
    let mut out = vec![(Handle::Start, end(0.0)), (Handle::End, end(long))];
    if w.attach_top.is_none() {
        out.push((Handle::Top, on(long / 2.0, m.own_top(w))));
    }
    if w.attach_base.is_none() {
        out.push((Handle::Base, on(long / 2.0, m.own_base(w))));
    }
    out
}

fn column_handles(m: &Model, e: &Element, c: &Column) -> Vec<(Handle, P3)> {
    let (bottom, top) = m.column_span(e);
    let on = |z: f64| [c.at.0, c.at.1, z];
    // Give the placement and the base arrow separate hit targets.
    let mut out = vec![(Handle::Place, on((bottom + top) * 0.5))];
    if c.attach_top.is_none() {
        out.push((Handle::Top, on(top)));
    }
    if c.attach_base.is_none() {
        out.push((Handle::Base, on(bottom)));
    }
    out
}

/// A selected wall's location line in a 3D view, as a plan shows it: along its base, from its start to its end; on a curved
/// wall, along its arc. None for what isn't a wall.
pub fn location_line(m: &Model, id: Id) -> Vec<P3> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    let axis = w.axis();
    let long = axis.length();
    // Sampled, so a curved one's arc and a base that follows a sloping floor show as they are.
    let n = if axis.centre().is_some() || w.attach_base.is_some() { 32 } else { 1 };
    (0..=n)
        .map(|i| {
            let s = long * f64::from(i) / f64::from(n);
            let q = axis.at(s, 0.0);
            [q.0, q.1, walls::base_at(m, w, s)]
        })
        .collect()
}

/// Height `z`, or the level within `reach` mm of it, nearest first: where a dragged top or base lands.
pub fn settled(m: &Model, z: f64, reach: f64) -> f64 {
    m.lookup()
        .levels()
        .filter_map(|id| m.level(id).map(|l| l.elevation))
        .filter(|l| (l - z).abs() <= reach)
        .min_by(|a, b| (a - z).abs().total_cmp(&(b - z).abs()))
        .unwrap_or(z)
}

/// The command a drag of `handle` makes: to height `z` for an arrow, over to plan point `to` for the rest. A base keeps its
/// element's top where it is, as far as its top constraint lets it. None for a drag that changes nothing, or what has no such
/// handle.
pub fn command(m: &Model, id: Id, handle: Handle, to: P2, z: f64) -> Option<(&'static str, Value)> {
    const EPS: f64 = 1e-6;
    let vertical = |own_base: f64, own_top: f64, top_level: bool, height: f64, base_offset: f64, top_offset: f64| match handle {
        Handle::Top if (z - own_top).abs() <= EPS => None,
        Handle::Top if top_level => Some(json!({"id": id, "top_offset": top_offset + z - own_top})),
        Handle::Top => Some(json!({"id": id, "height": height + z - own_top})),
        Handle::Base if (z - own_base).abs() <= EPS => None,
        Handle::Base if top_level => Some(json!({"id": id, "base_offset": base_offset + z - own_base})),
        Handle::Base => Some(json!({"id": id, "base_offset": base_offset + z - own_base, "height": height - (z - own_base)})),
        _ => None,
    };
    match (m.elements.get(id)?, handle) {
        (Element::Floor(f), Handle::Top) => {
            let by = z - floor_grip(m, f)?[2];
            (by.abs() > EPS).then(|| ("modify", json!({"id":id,"offset":f.offset+by})))
        }
        (e @ Element::Beam(r), Handle::Top) => {
            let by = z - m.run_geom(e)?.centre_point(0.5)[2];
            if by.abs() <= EPS {
                return None;
            }
            let mut p = json!({"id":id,"offset":r.offset+by});
            if let Some(end) = r.end_offset {
                p["end_offset"] = json!(end + by);
            }
            Some(("modify", p))
        }
        (
            Element::Wall(crate::model::Wall { start: a, end: b, .. }) | Element::Beam(crate::model::Run { start: a, end: b, .. }),
            Handle::Start | Handle::End,
        ) => {
            let start = handle == Handle::Start;
            let by = to - if start { *a } else { *b };
            (by.length() > EPS).then(|| ("move", json!({"ids": [id], "by": [by.0, by.1], "end": if start { "start" } else { "end" }})))
        }
        (Element::Wall(w), Handle::Top | Handle::Base) => {
            vertical(m.own_base(w), m.own_top(w), w.top_level.is_some(), w.height, w.base_offset, w.top_offset).map(|p| ("modify", p))
        }
        (Element::Column(c) | Element::StructuralColumn(c), Handle::Place) => {
            let by = to - c.at;
            (by.length() > EPS).then(|| ("move", json!({"ids": [id], "by": [by.0, by.1]})))
        }
        (Element::Column(c) | Element::StructuralColumn(c), Handle::Top | Handle::Base) => {
            vertical(m.column_own_base(c), m.column_own_top(c), c.top_level.is_some(), c.height, c.base_offset, c.top_offset)
                .map(|p| ("modify", p))
        }
        // A scope box's top or bottom to the height; a side out (or in) to the point, square to itself.
        (Element::ScopeBox(b), Handle::Top) => ((z - b.top).abs() > EPS).then(|| ("modify", json!({"id": id, "top": z}))),
        (Element::ScopeBox(b), Handle::Base) => ((z - b.bottom).abs() > EPS).then(|| ("modify", json!({"id": id, "bottom": z}))),
        (Element::ScopeBox(b), Handle::Face(k)) => {
            let out = arrow(m, id, handle)?;
            let a = *b.outline.get(k)?;
            let by = (to - a).dot(P2(out[0], out[1]));
            (by.abs() > EPS).then(|| ("scope_box_edge", json!({"id": id, "edge": k, "to": [to.0, to.1]})))
        }
        (Element::Shell(s), _) => {
            let new = s.dragged(m, handle, to)?;
            let was = json!(s);
            let mut changed = json!(new).as_object().cloned().unwrap_or_default();
            changed.retain(|k, v| was.get(k) != Some(v));
            changed.insert("id".into(), json!(id));
            (changed.len() > 1).then_some(("modify", Value::Object(changed)))
        }
        _ => None,
    }
}

/// How element `id` would stand with `handle` dragged there, as closed outlines in space: a wall's rectangle along its line, a
/// column's outline at its base and its top.
pub fn preview(m: &Model, id: Id, handle: Handle, to: P2, z: f64) -> Vec<Vec<P3>> {
    let mid = |lo: f64, hi: f64| match handle {
        Handle::Top => (lo, z),
        Handle::Base => (z, hi),
        _ => (lo, hi),
    };
    match m.elements.get(id) {
        Some(Element::Floor(f)) => {
            let Some(p) = floor_grip(m, f) else { return Vec::new() };
            let by = z - p[2];
            let top = m.floor_top(f);
            std::iter::once(&f.boundary)
                .chain(&f.openings)
                .map(|ring| ring.iter().map(|&q| [q.0, q.1, top.at(q) + m.shape_height(f, q) + by]).collect())
                .collect()
        }
        Some(Element::Beam(r)) => {
            let mut next = r.clone();
            match handle {
                Handle::Start => next.start = to,
                Handle::End => next.end = to,
                _ => {}
            }
            if next.start.dist(next.end) < 1e-6 {
                return Vec::new();
            }
            let Some(g) = m.run_geom(&Element::Beam(next)) else { return Vec::new() };
            let by = if handle == Handle::Top { z - g.centre_point(0.5)[2] } else { 0. };
            let n = if g.half_angle == 0. { 1 } else { 32 };
            let axis: Vec<_> = (0..=n)
                .map(|i| {
                    let mut p = g.centre_point(f64::from(i) / f64::from(n));
                    p[2] += by;
                    p
                })
                .collect();
            // The centre line is open, including on an arc.
            axis.windows(2).map(|pair| pair.to_vec()).collect()
        }
        Some(Element::Wall(w)) => {
            let (lo, hi) = mid(m.base_z(w), m.top_z(w));
            let (a, b) = match handle {
                Handle::Start => (to, w.end),
                Handle::End => (w.start, to),
                _ => (w.start, w.end),
            };
            vec![vec![[a.0, a.1, lo], [b.0, b.1, lo], [b.0, b.1, hi], [a.0, a.1, hi]]]
        }
        Some(e @ (Element::Column(c) | Element::StructuralColumn(c))) => {
            let (lo, hi) = m.column_span(e);
            let (lo, hi) = mid(lo, hi);
            let by = if handle == Handle::Place { to - c.at } else { P2(0.0, 0.0) };
            if let Some(ty) = m.column_type(e).filter(|ty| !ty.steps.is_empty()) {
                let mut rings = Vec::new();
                for (low, high, w, d) in ty.sections(lo, hi) {
                    let ring = c.rectangle(w, d);
                    for z in [low, high] {
                        rings.push(ring.iter().map(|q| [q.0 + by.0, q.1 + by.1, z]).collect());
                    }
                }
                return rings;
            }
            let ring = m.column_outline(e);
            [lo, hi].iter().map(|h| ring.iter().map(|q| [q.0 + by.0, q.1 + by.1, *h]).collect()).collect()
        }
        // A scope box: its outline round its bottom and round its top, the face held where the pointer is.
        Some(Element::ScopeBox(b)) => {
            let (lo, hi) = mid(b.bottom, b.top);
            let ring = match handle {
                Handle::Face(k) => {
                    let (Some(a), Some(out)) = (b.outline.get(k), arrow(m, id, handle)) else { return Vec::new() };
                    b.edge_moved(k, (to - *a).dot(P2(out[0], out[1]))).unwrap_or_else(|| b.outline.clone())
                }
                _ => b.outline.clone(),
            };
            [lo, hi].iter().map(|h| ring.iter().map(|q| [q.0, q.1, *h]).collect()).collect()
        }
        Some(Element::Shell(s)) => s.dragged(m, handle, to).map(|s| s.wires(m)).unwrap_or_default(),
        _ => Vec::new(),
    }
}
