//! A body of flat faces: its points, its faces as rings over them, and which of its edges are smooth or unseen. A morph is made
//! of one. `build.rs` makes them, `edit.rs` changes them, `flat.rs` puts triangles and faces in one plane back together,
//! `seen.rs` says what a plan shows of one; nothing here knows a model.
//!
//! A face's outline runs counter-clockwise seen from outside and its holes clockwise, so a body that closes has each of its
//! edges once in each direction. One that doesn't is a skin: it has an area and no volume.

use crate::geom::P2;
use crate::model::MAX_COORD;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
use std::collections::HashMap;

mod build;
mod ears;
mod edit;
mod flat;
mod seen;
pub use seen::Surface;
#[cfg(test)]
mod tests;

pub use build::MAX_SEGMENTS;

/// The most faces a body has.
pub const MAX_FACES: usize = 100_000;

/// The most corners all its faces have together.
pub const MAX_CORNERS: usize = 400_000;

/// The most corners one face has, its holes' with them.
pub const MAX_RING: usize = 4_096;

/// Points nearer than this are one, mm, and a point nearer than this to a plane or a line lies on it.
pub const NEAR: f64 = 0.01;

/// One flat face.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// Its corners, as places among the body's points: counter-clockwise seen from outside.
    pub ring: Vec<u32>,
    /// The holes in it, each clockwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<u32>>,
    /// What it is finished in, where that isn't what the body is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
}

impl Face {
    pub fn of(ring: Vec<u32>) -> Face {
        Face { ring, ..Face::default() }
    }

    /// Its outline and its holes.
    pub fn rings(&self) -> impl Iterator<Item = &Vec<u32>> {
        std::iter::once(&self.ring).chain(&self.holes)
    }

    fn rings_mut(&mut self) -> impl Iterator<Item = &mut Vec<u32>> {
        std::iter::once(&mut self.ring).chain(&mut self.holes)
    }

    /// Its edges, each in the direction its ring runs.
    pub fn edges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.rings().flat_map(|r| sides(r))
    }

    pub fn corners(&self) -> usize {
        self.rings().map(Vec::len).sum()
    }
}

/// How an edge that joins two faces shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    /// A line.
    #[default]
    Hard,
    /// Its faces shade into each other, with no line between them.
    Soft,
    /// No line, and its faces shaded each by itself.
    Hidden,
}

/// An edge that isn't hard: the places of its ends among the body's points, the lower first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub ends: [u32; 2],
    pub kind: EdgeKind,
}

/// See the module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Polyhedron {
    pub points: Vec<P3>,
    pub faces: Vec<Face>,
    /// Those of its edges that are soft or hidden; the rest are hard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<Edge>,
}

/// A ring's edges, each to its next corner.
fn sides(ring: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    let next = ring.iter().skip(1).chain(ring.first());
    ring.iter().copied().zip(next.copied())
}

/// An edge whichever way it runs.
fn either(a: u32, b: u32) -> [u32; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

fn length(v: P3) -> f64 {
    dot(v, v).sqrt()
}

/// Two axes that lie in the plane `n` stands on; with it they are right-handed.
pub fn axes(n: P3) -> [P3; 2] {
    let aside = if n[0].abs() < 0.6 { [1., 0., 0.] } else { [0., 1., 0.] };
    let u = unit(cross(aside, n));
    [u, cross(n, u)]
}

/// How far `p` is from the segment between `a` and `b`, and how far along it, 0 to 1.
fn off_segment(p: P3, a: P3, b: P3) -> (f64, f64) {
    let along = sub(b, a);
    let len = dot(along, along);
    let t = if len > 0. { (dot(sub(p, a), along) / len).clamp(0., 1.) } else { 0. };
    (length(sub(p, add(a, mul(along, t)))), t)
}

impl Polyhedron {
    /// Point `i`; the origin for one it hasn't, which `check` refuses.
    pub fn point(&self, i: u32) -> P3 {
        self.points.get(i as usize).copied().unwrap_or_default()
    }

    /// Whether it is a body that can be drawn: sizes, numbers and places in range, and every face an outline that has an area
    /// and doesn't cross itself.
    pub fn check(&self) -> Result<(), String> {
        if self.faces.is_empty() {
            return Err("it has no faces".into());
        }
        let corners: usize = self.faces.iter().map(Face::corners).sum();
        if self.faces.len() > MAX_FACES || corners > MAX_CORNERS || self.points.len() > MAX_CORNERS || self.edges.len() > MAX_CORNERS {
            return Err(format!("it has {} faces of {corners} corners; it may have {MAX_FACES} of {MAX_CORNERS}", self.faces.len()));
        }
        if self.points.iter().flatten().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
            return Err(format!("a point isn't within {MAX_COORD} mm"));
        }
        for (i, f) in self.faces.iter().enumerate() {
            if f.corners() > MAX_RING {
                return Err(format!("face {i} has {} corners, more than the {MAX_RING} one may have", f.corners()));
            }
            if f.rings().any(|r| r.len() < 3) {
                return Err(format!("face {i} has a ring of fewer than 3 corners"));
            }
            if let Some(p) = f.rings().flatten().find(|p| **p as usize >= self.points.len()) {
                return Err(format!("face {i} names point {p}; there are {}", self.points.len()));
            }
            if f.edges().any(|(a, b)| a == b) {
                return Err(format!("face {i} has a corner twice in a row"));
            }
            self.face_triangles(i).map_err(|why| format!("face {i} {why}"))?;
        }
        if let Some(e) = self.edges.iter().find(|e| e.ends[0] >= e.ends[1] || e.ends[1] as usize >= self.points.len()) {
            return Err(format!("edge {:?} isn't between two of its points, the lower first", e.ends));
        }
        Ok(())
    }

    /// Twice the area of face `f`, its holes taken from it, along its normal (Newell's sum, which a face a little out of flat
    /// has too).
    fn area_vector(&self, f: &Face) -> P3 {
        let origin = f.ring.first().map(|p| self.point(*p)).unwrap_or_default();
        f.edges().fold([0.; 3], |sum, (a, b)| add(sum, cross(sub(self.point(a), origin), sub(self.point(b), origin))))
    }

    /// Which way face `i` looks: a unit vector, or nothing for a face of no area.
    pub fn normal(&self, i: usize) -> P3 {
        let n = self.faces.get(i).map(|f| unit(self.area_vector(f))).unwrap_or_default();
        // Along an axis it is that axis, so what is moved along it keeps its other places to the last bit.
        if n.iter().any(|v| v.abs() > 1. - 1e-13) { n.map(f64::round) } else { n }
    }

    /// The area of face `i`, mm².
    pub fn face_area(&self, i: usize) -> f64 {
        self.faces.get(i).map_or(0., |f| length(self.area_vector(f)) / 2.)
    }

    /// Face `i` in triangles.
    pub fn face_triangles(&self, i: usize) -> Result<Vec<[P3; 3]>, String> {
        let Some(f) = self.faces.get(i) else { return Ok(Vec::new()) };
        let places = self.face_places(f)?;
        Ok(places.into_iter().map(|t| t.map(|p| self.point(p))).collect())
    }

    /// A face in triangles, as places among the points.
    fn face_places(&self, f: &Face) -> Result<Vec<[u32; 3]>, String> {
        let normal = unit(self.area_vector(f));
        if normal == [0.; 3] {
            return Err("has no area".into());
        }
        let [u, v] = axes(normal);
        let origin = f.ring.first().map(|p| self.point(*p)).unwrap_or_default();
        let flat = |p: &u32| {
            let d = sub(self.point(*p), origin);
            P2(dot(d, u), dot(d, v))
        };
        let rings: Vec<Vec<P2>> = f.rings().map(|r| r.iter().map(flat).collect()).collect();
        let all: Vec<u32> = f.rings().flatten().copied().collect();
        let at = |k: usize| all.get(k).copied().unwrap_or_default();
        ears::cut(&rings).map(|t| t.into_iter().map(|t| t.map(at)).collect()).ok_or_else(|| "crosses itself".into())
    }

    /// All of it in triangles, each with the face it is of; a face that can't be is left out.
    pub fn triangles(&self) -> Vec<([P3; 3], usize)> {
        let of = |i: usize| self.face_triangles(i).unwrap_or_default().into_iter().map(move |t| (t, i));
        (0..self.faces.len()).flat_map(of).collect()
    }

    /// Whether every edge joins two faces, so it encloses a volume.
    pub fn closed(&self) -> bool {
        self.rims().is_empty()
    }

    /// The edges that no other face runs back along, as their faces run.
    fn rims(&self) -> Vec<(u32, u32)> {
        let mut net: BTreeMap<[u32; 2], i32> = BTreeMap::new();
        for (a, b) in self.faces.iter().flat_map(Face::edges) {
            *net.entry(either(a, b)).or_default() += if a < b { 1 } else { -1 };
        }
        let run = |([a, b], n): ([u32; 2], i32)| {
            let edge = if n > 0 { (a, b) } else { (b, a) };
            std::iter::repeat_n(edge, n.unsigned_abs() as usize)
        };
        net.into_iter().flat_map(run).collect()
    }

    /// What it encloses, mm³; nothing for a skin.
    pub fn volume(&self) -> f64 {
        if self.closed() { self.signed_volume() } else { 0. }
    }

    /// What it would enclose with its rim joined to its first point: below zero when its faces look inwards.
    fn signed_volume(&self) -> f64 {
        let origin = self.points.first().copied().unwrap_or_default();
        self.faces
            .iter()
            .map(|f| {
                let at = f.ring.first().map(|p| self.point(*p)).unwrap_or_default();
                dot(sub(at, origin), self.area_vector(f)) / 6.
            })
            .sum()
    }

    /// The area of all its faces, mm².
    pub fn area(&self) -> f64 {
        (0..self.faces.len()).map(|i| self.face_area(i)).sum()
    }

    /// `other` beside it, as it is.
    pub fn add(&mut self, other: &Polyhedron) {
        let first = self.points.len() as u32;
        let ring = |r: &Vec<u32>| r.iter().map(|p| p + first).collect::<Vec<u32>>();
        self.points.extend(&other.points);
        self.faces.extend(other.faces.iter().map(|f| Face {
            ring: ring(&f.ring),
            holes: f.holes.iter().map(ring).collect(),
            finish: f.finish.clone(),
        }));
        self.edges.extend(other.edges.iter().map(|e| Edge { ends: e.ends.map(|p| p + first), kind: e.kind }));
    }

    /// Its lowest and its highest corner.
    pub fn bounds(&self) -> Option<[P3; 2]> {
        let mut used = self.faces.iter().flat_map(|f| &f.ring).map(|p| self.point(*p));
        let first = used.next()?;
        Some(used.fold([first; 2], |[lo, hi], p| [std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))]))
    }

    /// Its edges, each once, with the faces it joins.
    pub fn joins(&self) -> BTreeMap<[u32; 2], Vec<usize>> {
        let mut out: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
        for (i, f) in self.faces.iter().enumerate() {
            for (a, b) in f.edges() {
                out.entry(either(a, b)).or_default().push(i);
            }
        }
        out
    }

    /// How the edge between points `a` and `b` shows.
    pub fn kind(&self, a: u32, b: u32) -> EdgeKind {
        let ends = either(a, b);
        self.edges.iter().find(|e| e.ends == ends).map_or(EdgeKind::Hard, |e| e.kind)
    }

    /// Those of its edges that are soft or hidden.
    pub fn kinds(&self) -> HashMap<[u32; 2], EdgeKind> {
        self.edges.iter().map(|e| (e.ends, e.kind)).collect()
    }

    /// The faces the ray from `eye` along `way` meets first: that face and where.
    pub fn hit(&self, eye: P3, way: P3) -> Option<(usize, P3)> {
        let mut near: Option<(f64, usize)> = None;
        for ([a, b, c], face) in self.triangles() {
            let (ab, ac) = (sub(b, a), sub(c, a));
            let h = cross(way, ac);
            let det = dot(ab, h);
            if det.abs() < 1e-12 {
                continue;
            }
            let s = sub(eye, a);
            let u = dot(s, h) / det;
            let q = cross(s, ab);
            let v = dot(way, q) / det;
            let t = dot(ac, q) / det;
            if u >= -1e-9 && v >= -1e-9 && u + v <= 1. + 1e-9 && t > 0. && near.is_none_or(|(d, _)| t < d) {
                near = Some((t, face));
            }
        }
        near.map(|(t, face)| (face, add(eye, mul(way, t))))
    }

    /// Each of its points taken somewhere else. `mirrors` says the move turns it inside out, so its faces are run the other way.
    #[must_use]
    pub fn moved(&self, to: impl Fn(P3) -> P3, mirrors: bool) -> Polyhedron {
        let mut out = self.clone();
        out.points = out.points.into_iter().map(to).collect();
        if mirrors {
            out.flip();
        }
        out
    }

    fn flip(&mut self) {
        self.faces.iter_mut().flat_map(Face::rings_mut).for_each(|r| r.reverse());
    }

    /// Points that no face has gone, and the edges between them; faces of fewer than three corners gone with them.
    fn tidy(&mut self) {
        for f in &mut self.faces {
            for r in f.rings_mut() {
                r.dedup();
                while r.len() > 1 && r.first() == r.last() {
                    r.pop();
                }
            }
            f.holes.retain(|h| h.len() >= 3);
        }
        self.faces.retain(|f| f.ring.len() >= 3);
        let mut places: HashMap<u32, u32> = HashMap::new();
        let mut points = Vec::new();
        for p in self.faces.iter_mut().flat_map(Face::rings_mut).flatten() {
            let old = *p;
            *p = *places.entry(old).or_insert_with(|| {
                points.push(self.points.get(old as usize).copied().unwrap_or_default());
                (points.len() - 1) as u32
            });
        }
        self.points = points;
        let mut joined: std::collections::HashSet<[u32; 2]> = std::collections::HashSet::new();
        joined.extend(self.faces.iter().flat_map(Face::edges).map(|(a, b)| either(a, b)));
        let moved = |e: &Edge| {
            let [a, b] = e.ends.map(|p| places.get(&p).copied());
            Some(Edge { ends: either(a?, b?), kind: e.kind })
        };
        let mut edges: Vec<Edge> =
            self.edges.iter().filter_map(moved).filter(|e| e.kind != EdgeKind::Hard && joined.contains(&e.ends)).collect();
        edges.sort_by_key(|e| e.ends);
        edges.dedup_by_key(|e| e.ends);
        self.edges = edges;
    }
}
