//! What of a body's edges is seen from above between two heights: what a plan draws of it.

use super::EdgeKind;
use super::Polyhedron;
use super::either;
use crate::geom::P2;
use crate::view3d::P3;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::sub;
use std::collections::HashMap;

/// Past this many edges against triangles, a body's edges are drawn without asking what hides them.
const WORK: usize = 20_000_000;

/// How much higher what hides an edge is, mm.
const OVER: f64 = 0.05;

/// A triangle that hides what is under it: its corners in plan, counter-clockwise, and its plane's height there.
struct Cover {
    corners: [P2; 3],
    at: P2,
    height: f64,
    slope: P2,
    low: P2,
    high: P2,
    face: usize,
}

impl Cover {
    fn of(t: &[P3; 3], face: usize) -> Option<Cover> {
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let flat = t.map(|p| P2(p[0], p[1]));
        if n[2].abs() < 1e-6 * (n[0].abs() + n[1].abs()) || n[2].abs() < 1e-9 {
            return None;
        }
        let [a, b, c] = flat;
        let (low, high) = (P2(a.0.min(b.0).min(c.0), a.1.min(b.1).min(c.1)), P2(a.0.max(b.0).max(c.0), a.1.max(b.1).max(c.1)));
        let corners = if n[2] > 0. { [a, b, c] } else { [a, c, b] };
        Some(Cover { corners, at: a, height: t[0][2], slope: P2(-n[0] / n[2], -n[1] / n[2]), low, high, face })
    }

    /// The stretch of the edge from `p` to `q` it hides, as shares of it: where it is over it, and over it by [`OVER`], but not
    /// past `top`.
    fn hides(&self, p: P3, q: P3, top: f64) -> Option<(f64, f64)> {
        let (a, b) = (P2(p[0], p[1]), P2(q[0], q[1]));
        if a.0.min(b.0) > self.high.0 || a.0.max(b.0) < self.low.0 || a.1.min(b.1) > self.high.1 || a.1.max(b.1) < self.low.1 {
            return None;
        }
        let (mut from, mut to) = (0f64, 1f64);
        // Each condition is linear along the edge: `x` at its start, `y` at its end, held where it is above zero.
        let mut keep = |x: f64, y: f64| {
            if x <= 0. && y <= 0. {
                to = -1.;
            } else if x < 0. {
                from = from.max(x / (x - y));
            } else if y < 0. {
                to = to.min(x / (x - y));
            }
        };
        let [u, v, w] = self.corners;
        for (c, d) in [(u, v), (v, w), (w, u)] {
            let along = (d - c).unit();
            // What lies just under its side is hidden too: the foot of an upright face.
            keep(along.cross(a - c) + 0.01, along.cross(b - c) + 0.01);
        }
        let over = |p: P3| self.height + self.slope.dot(P2(p[0], p[1]) - self.at) - p[2];
        keep(over(p) - OVER, over(q) - OVER);
        keep(top - over(p) - p[2], top - over(q) - q[2]);
        (to - from > 1e-9).then_some((from, to))
    }
}

/// What a face is a part of, as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Surface {
    /// A face on its own. Those of one number meet each other only where they turn: a line between two of them is an edge.
    Flat(u8),
    /// One of a curved surface's, known by its first face.
    Curved(usize),
}

/// The first of `i`'s set, as `root` links them.
fn top(root: &[usize], mut i: usize) -> usize {
    while let Some(&up) = root.get(i).filter(|&&up| up != i) {
        i = up;
    }
    i
}

impl Polyhedron {
    /// The lines a plan draws of its hard edges and of its outline between heights `low` and `high`: what of each is seen from above, what is over
    /// `high` cut off and out of the way. Lines over each other are one.
    pub fn seen(&self, low: f64, high: f64) -> Vec<(P2, P2)> {
        let quiet = self.kinds();
        let up: Vec<bool> = (0..self.faces.len()).map(|i| self.normal(i)[2] > 1e-6).collect();
        let faces_up = |i: &usize| up.get(*i).copied().unwrap_or_default();
        // Where what faces up ends, a soft edge is the outline of what it is of.
        let outline = |of: &[usize]| of.iter().any(faces_up) && !of.iter().all(faces_up);
        let cut = |a: P3, b: P3| -> Option<(P3, P3)> {
            let (mut from, mut to) = (0f64, 1f64);
            for (x, y) in [(a[2] - low, b[2] - low), (high - a[2], high - b[2])] {
                if x < 0. && y < 0. {
                    return None;
                }
                if x < 0. {
                    from = from.max(x / (x - y));
                } else if y < 0. {
                    to = to.min(x / (x - y));
                }
            }
            let at = |t: f64| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
            (to > from).then(|| (at(from), at(to)))
        };
        let mut edges: Vec<((P3, P3), Vec<usize>)> = self
            .joins()
            .into_iter()
            .filter(|(e, of)| quiet.get(e).is_none_or(|k| *k == EdgeKind::Hard) || outline(of))
            .filter_map(|([a, b], of)| Some((cut(self.point(a), self.point(b))?, of)))
            .filter(|((a, b), _)| P2(a[0], a[1]).dist(P2(b[0], b[1])) > 0.05)
            .collect();
        // The higher first, so of two over each other the one that is seen is kept.
        edges.sort_by(|a, b| (b.0.0[2] + b.0.1[2]).total_cmp(&(a.0.0[2] + a.0.1[2])));
        let mut said: HashMap<[[i64; 2]; 2], ()> = HashMap::new();
        edges.retain(|((a, b), _)| {
            let [p, q] = [a, b].map(|p| [(p[0] * 10.).round() as i64, (p[1] * 10.).round() as i64]);
            said.insert(if p <= q { [p, q] } else { [q, p] }, ()).is_none()
        });
        let covers: Vec<Cover> =
            self.triangles().iter().filter(|(t, _)| t.iter().any(|p| p[2] > low)).filter_map(|(t, face)| Cover::of(t, *face)).collect();
        let whole = edges.len().saturating_mul(covers.len()) > WORK;
        let mut out = Vec::new();
        for ((a, b), of) in edges {
            let above = || covers.iter().filter(|c| !of.contains(&c.face));
            let mut hidden: Vec<(f64, f64)> = if whole { Vec::new() } else { above().filter_map(|c| c.hides(a, b, high)).collect() };
            hidden.sort_by(|x, y| x.0.total_cmp(&y.0));
            let (p, q) = (P2(a[0], a[1]), P2(b[0], b[1]));
            let least = 0.05 / p.dist(q);
            let mut at = 0.;
            for (from, to) in hidden.into_iter().chain([(1., 1.)]) {
                if from - at > least {
                    out.push((p + (q - p) * at, p + (q - p) * from));
                }
                at = f64::max(at, to);
            }
        }
        out
    }

    /// The lines a level plane at `z` cuts its faces in: closed rings round a solid, open ones across a skin.
    pub fn sliced(&self, z: f64) -> Vec<(P2, P2)> {
        let mut out = Vec::new();
        for (t, _) in self.triangles() {
            let ends: Vec<P2> = [(0, 1), (1, 2), (2, 0)]
                .into_iter()
                .filter_map(|(i, j)| {
                    let (a, b) = (t[i], t[j]);
                    let across = (a[2] < z) != (b[2] < z);
                    across.then(|| {
                        let s = (z - a[2]) / (b[2] - a[2]);
                        P2(a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s)
                    })
                })
                .collect();
            if let [a, b] = ends[..]
                && a.dist(b) > 1e-6
            {
                out.push((a, b));
            }
        }
        out
    }

    /// The bodies it is made of that touch nowhere along an edge: each with whether it closes.
    pub fn bodies(&self) -> Vec<(Polyhedron, bool)> {
        let mut root: Vec<usize> = (0..self.faces.len()).collect();
        for faces in self.joins().into_values() {
            for pair in faces.windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|i| top(&root, i));
                if let Some(r) = root.get_mut(a.max(b)) {
                    *r = a.min(b);
                }
            }
        }
        let mut parts: std::collections::BTreeMap<usize, Vec<super::Face>> = std::collections::BTreeMap::new();
        for (i, f) in self.faces.iter().enumerate() {
            parts.entry(top(&root, i)).or_default().push(f.clone());
        }
        if parts.len() < 2 {
            return vec![(self.clone(), self.closed())];
        }
        parts
            .into_values()
            .map(|faces| {
                let mut part = Polyhedron { points: self.points.clone(), faces, edges: self.edges.clone() };
                part.tidy();
                let closed = part.closed();
                (part, closed)
            })
            .collect()
    }

    /// The surface each face is of: faces that meet along a soft or a hidden edge are one curved surface.
    pub fn surfaces(&self) -> Vec<Surface> {
        let (joins, quiet) = (self.joins(), self.kinds());
        let mut root: Vec<usize> = (0..self.faces.len()).collect();
        for (e, faces) in &joins {
            if quiet.get(e).is_some_and(|k| *k != EdgeKind::Hard) {
                for pair in faces.windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|i| top(&root, i));
                    if let Some(r) = root.get_mut(a.max(b)) {
                        *r = a.min(b);
                    }
                }
            }
        }
        let mut many = vec![0usize; self.faces.len()];
        let roots: Vec<usize> = (0..self.faces.len()).map(|i| top(&root, i)).collect();
        roots.iter().for_each(|r| many[*r] += 1);
        let curved = |i: usize| roots.get(i).is_some_and(|r| many[*r] > 1);
        // Two flat faces that hardly turn where they meet are told apart by their sets.
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); self.faces.len()];
        let normals: Vec<P3> = (0..self.faces.len()).map(|i| self.normal(i)).collect();
        for faces in joins.values() {
            for (k, &a) in faces.iter().enumerate() {
                for &b in faces.get(k + 1..).into_iter().flatten().filter(|b| **b != a && !curved(a) && !curved(**b)) {
                    if dot(normals[a], normals[b]).abs() > 0.93 {
                        near[a].push(b);
                        near[b].push(a);
                    }
                }
            }
        }
        let mut sets: Vec<Option<u8>> = vec![None; self.faces.len()];
        for i in 0..sets.len() {
            let taken: Vec<u8> = near[i].iter().filter_map(|j| sets[*j]).collect();
            sets[i] = (0..u8::MAX).find(|c| !taken.contains(c)).or(Some(u8::MAX));
        }
        (0..self.faces.len()).map(|i| if curved(i) { Surface::Curved(roots[i]) } else { Surface::Flat(sets[i].unwrap_or(0)) }).collect()
    }

    /// The edge between `a` and `b` as `edges` names it.
    pub fn edge(a: u32, b: u32) -> [u32; 2] {
        either(a, b)
    }
}
