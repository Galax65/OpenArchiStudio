//! What changes a body: a face pushed, corners moved, edges rounded, solids combined, a skin closed.

use super::Edge;
use super::EdgeKind;
use super::Face;
use super::NEAR;
use super::Polyhedron;
use super::axes;
use super::either;
use super::length;
use super::off_segment;
use crate::csg;
use crate::geom::P2;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;

/// Faces that turn from each other by less than this are the panels of one curved surface, degrees.
const SMOOTH: f64 = 31.;

/// The corners of an arc from `p` to `q` through `via`, in `n` pieces, its ends apart, and the way its plane looks.
fn arc(p: P3, q: P3, via: P3, n: u32) -> Result<(Vec<P3>, P3), String> {
    let chord = sub(q, p);
    let normal = unit(cross(sub(via, p), chord));
    let half = length(chord) / 2.;
    let rise = off_segment(via, p, q).0;
    if normal == [0.; 3] || rise < NEAR {
        return Err("the arc goes through a place off the edge".into());
    }
    // In the plane of the three places: x along the chord, y towards the arc, the chord's middle at zero.
    let (x, y) = (unit(chord), unit(cross(chord, normal)));
    let middle = mul(add(p, q), 0.5);
    let v = P2(dot(sub(via, middle), x), dot(sub(via, middle), y));
    // The centre is on the y axis, as far from `via` as from the ends.
    let centre = (v.0 * v.0 + v.1 * v.1 - half * half) / (2. * v.1);
    let radius = half.hypot(centre);
    let (from, to) = ((-centre).atan2(-half), (-centre).atan2(half));
    let turn = (to - from).rem_euclid(std::f64::consts::TAU);
    // The way round that passes `via`, on the side y points to.
    let sweep = if v.1 > 0. { turn - std::f64::consts::TAU } else { turn };
    let place = |k: u32| {
        let t = from + sweep * f64::from(k) / f64::from(n);
        add(middle, add(mul(x, radius * t.cos()), mul(y, centre + radius * t.sin())))
    };
    Ok(((1..n).map(place).collect(), normal))
}

/// The corners of `arc` as `ring` goes through them, where it does.
fn run(ring: &[u32], arc: &[u32]) -> Option<Vec<u32>> {
    let (a, b) = (arc.first()?, arc.get(1)?);
    let n = ring.len();
    let steps = |p: &u32, q: &u32| (0..n).any(|i| ring.get(i) == Some(p) && ring.get((i + 1) % n) == Some(q));
    if steps(a, b) {
        return Some(arc.to_vec());
    }
    steps(b, a).then(|| arc.iter().rev().copied().collect())
}

impl Polyhedron {
    fn face(&self, i: usize) -> Result<&Face, String> {
        self.faces.get(i).ok_or_else(|| format!("there is no face {i}; it has {}", self.faces.len()))
    }

    /// The faces the edge between points `a` and `b` joins.
    fn beside(&self, a: u32, b: u32) -> Vec<usize> {
        let ends = either(a, b);
        (0..self.faces.len()).filter(|&i| self.faces.get(i).is_some_and(|f| f.edges().any(|(p, q)| either(p, q) == ends))).collect()
    }

    /// A body that closes with its faces looking out.
    pub(super) fn outward(&mut self) {
        if self.closed() && self.signed_volume() < 0. {
            self.flip();
        }
    }

    /// Face `face` moved `by` along its own normal: out, or into the body below zero. The faces beside it follow where they
    /// stand square to it, and new ones close the gap where they don't. A skin's face raised becomes a solid. Pushed through to
    /// the other side, it leaves an opening.
    pub fn push(&mut self, face: usize, by: f64) -> Result<(), String> {
        let f = self.face(face)?.clone();
        let normal = self.normal(face);
        if !by.is_finite() || by.abs() < NEAR {
            return Err("a face is pushed or pulled by some distance".into());
        }
        if by < 0. && self.closed() && self.behind(face).is_some_and(|deep| -by > deep - NEAR) {
            let rings: Vec<Vec<P3>> = f.rings().map(|r| r.iter().map(|p| add(self.point(*p), normal)).collect()).collect();
            let mut tool = Polyhedron::default();
            for r in &rings {
                let first = tool.points.len() as u32;
                tool.points.extend(r);
                let ring = (first..first + r.len() as u32).collect();
                match tool.faces.first_mut() {
                    Some(f) => f.holes.push(ring),
                    None => tool.faces.push(Face { finish: f.finish.clone(), ..Face::of(ring) }),
                }
            }
            tool.push(0, by - 2.)?;
            *self = self.combined(&tool, csg::Operation::Subtract)?;
            return Ok(());
        }
        let top: Vec<P3> = f.rings().flatten().map(|p| add(self.point(*p), mul(normal, by))).collect();
        self.raise(face, &[top])
    }

    /// How far into the body face `face` can go before it meets another: from a place inside each of its triangles, near each
    /// corner.
    fn behind(&self, face: usize) -> Option<f64> {
        let normal = self.normal(face);
        let mut near: Option<f64> = None;
        for t in self.face_triangles(face).unwrap_or_default() {
            let middle = mul(add(add(t[0], t[1]), t[2]), 1. / 3.);
            for p in t.into_iter().map(|p| add(mul(p, 0.98), mul(middle, 0.02))).chain([middle]) {
                let eye = sub(p, mul(normal, NEAR / 4.));
                if let Some((_, q)) = self.hit(eye, mul(normal, -1.)) {
                    let deep = length(sub(q, p));
                    near = Some(near.map_or(deep, |d| d.min(deep)));
                }
            }
        }
        near
    }

    /// Face `face` carried along `path`, a line of points it starts at the first of: a tube of its section, mitred at each turn.
    pub fn sweep(&mut self, face: usize, path: &[P3]) -> Result<(), String> {
        let f = self.face(face)?;
        let ways: Vec<P3> = path.windows(2).filter_map(|w| if let [a, b] = w { Some(unit(sub(*b, *a))) } else { None }).collect();
        if ways.is_empty() || ways.contains(&[0.; 3]) {
            return Err("a face is carried along a line of two points or more, none twice in a row".into());
        }
        if dot(self.normal(face), ways.first().copied().unwrap_or_default()) < 0.05 {
            return Err("the line starts along the face or behind it; it goes out from it".into());
        }
        let mut section: Vec<P3> = f.rings().flatten().map(|p| self.point(*p)).collect();
        let mut sections = Vec::new();
        for (k, way) in ways.iter().enumerate() {
            let next = ways.get(k + 1).unwrap_or(way);
            let across = unit(add(*way, *next));
            let slope = dot(across, *way);
            if slope < 0.1 {
                return Err("the line turns back on itself too sharply to carry a face round".into());
            }
            let end = path.get(k + 1).copied().unwrap_or_default();
            section = section.iter().map(|p| add(*p, mul(*way, dot(sub(end, *p), across) / slope))).collect();
            sections.push(section.clone());
        }
        self.raise(face, &sections)
    }

    /// Face `face` moved through `sections`, its corners' places at each, with faces between them. Those of the first that lie
    /// in the plane of the face beside are made one with it.
    fn raise(&mut self, face: usize, sections: &[Vec<P3>]) -> Result<(), String> {
        let f = self.face(face)?.clone();
        let rims: HashSet<(u32, u32)> = self.rims().into_iter().collect();
        // Nothing beside it: it is its own underside.
        let skin = f.edges().all(|e| rims.contains(&e));
        let joins = self.joins();
        let mut layer: HashMap<u32, u32> = f.rings().flatten().map(|p| (*p, *p)).collect();
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (k, section) in sections.iter().enumerate() {
            let mut next = HashMap::new();
            for (p, at) in f.rings().flatten().zip(section) {
                next.entry(*p).or_insert_with(|| {
                    self.points.push(*at);
                    (self.points.len() - 1) as u32
                });
            }
            let on = |layer: &HashMap<u32, u32>, p: u32| layer.get(&p).copied().unwrap_or(p);
            for (a, b) in f.edges() {
                let side = Face { finish: f.finish.clone(), ..Face::of(vec![on(&layer, a), on(&layer, b), on(&next, b), on(&next, a)]) };
                self.faces.push(side);
                let new = self.faces.len() - 1;
                if self.kind(a, b) != EdgeKind::Hard {
                    self.edges.push(Edge { ends: either(on(&next, a), on(&next, b)), kind: self.kind(a, b) });
                }
                let neighbour = joins.get(&either(a, b)).into_iter().flatten().copied().find(|&i| i != face);
                if k == 0
                    && let Some(i) = neighbour
                    && self.level(i, new, true)
                {
                    groups.entry(i).or_insert_with(|| vec![i]).push(new);
                    // One surface with the face beside it, and finished as it is.
                    let finish = self.faces.get(i).and_then(|f| f.finish.clone());
                    if let Some(f) = self.faces.get_mut(new) {
                        f.finish = finish;
                    }
                }
            }
            layer = next;
        }
        if let Some(moved) = self.faces.get_mut(face) {
            moved.rings_mut().flatten().for_each(|p| *p = layer.get(p).copied().unwrap_or(*p));
        }
        if skin {
            let mut under = f;
            under.rings_mut().for_each(|r| r.reverse());
            self.faces.push(under);
        }
        self.join_faces(groups.into_values().collect());
        self.straighten();
        self.outward();
        self.sound()
    }

    /// What an edit must leave: faces that can be drawn, and a volume where it closes.
    fn sound(&self) -> Result<(), String> {
        self.check()?;
        if self.closed() && self.signed_volume() < NEAR {
            return Err("nothing would be left of it".into());
        }
        Ok(())
    }

    /// Points moved `by`; a face that is no longer flat is parted into ones that are.
    pub fn shift(&mut self, points: &[u32], by: P3) -> Result<(), String> {
        let which: HashSet<u32> = points.iter().copied().collect();
        if let Some(p) = which.iter().find(|p| **p as usize >= self.points.len()) {
            return Err(format!("there is no point {p}; it has {}", self.points.len()));
        }
        for p in &which {
            if let Some(at) = self.points.get_mut(*p as usize) {
                *at = add(*at, by);
            }
        }
        self.settle(&which)
    }

    /// Points put where they are given; a face that is no longer flat is parted into ones that are.
    pub fn place(&mut self, moves: &[(u32, P3)]) -> Result<(), String> {
        for (p, to) in moves {
            let count = self.points.len();
            *self.points.get_mut(*p as usize).ok_or_else(|| format!("there is no point {p}; it has {count}"))? = *to;
        }
        self.settle(&moves.iter().map(|(p, _)| *p).collect())
    }

    /// The faces of points `moved` made flat again.
    fn settle(&mut self, moved: &HashSet<u32>) -> Result<(), String> {
        let touched = |f: &Face| f.rings().flatten().any(|p| moved.contains(p));
        let faces = self.faces.iter().enumerate().filter(|(_, f)| touched(f)).map(|(i, _)| i).collect();
        self.flatten(&faces);
        self.tidy();
        self.outward();
        self.sound()
    }

    /// Every edge of face `face` moved `by` in its plane, out of the face or into it.
    pub fn offset(&mut self, face: usize, by: f64) -> Result<(), String> {
        let f = self.face(face)?.clone();
        let normal = self.normal(face);
        let mut moves: HashMap<u32, P3> = HashMap::new();
        for r in f.rings() {
            let n = r.len();
            let at = |i: usize| r.get(i % n).copied().unwrap_or_default();
            for i in 0..n {
                let (a, b, c) = (self.point(at(i + n - 1)), self.point(at(i)), self.point(at(i + 1)));
                let out = [cross(unit(sub(b, a)), normal), cross(unit(sub(c, b)), normal)];
                let both = add(out[0], out[1]);
                let share = dot(both, both);
                if share < 1e-6 {
                    return Err("two of its edges run back along each other".into());
                }
                moves.insert(at(i), mul(both, 2. * by / share));
            }
        }
        for (p, by) in &moves {
            if let Some(at) = self.points.get_mut(*p as usize) {
                *at = add(*at, *by);
            }
        }
        self.settle(&moves.into_keys().collect())
    }

    /// A corner put on the edge between points `a` and `b`, at the place on it nearest `at`.
    pub fn insert(&mut self, a: u32, b: u32, at: P3) -> Result<u32, String> {
        if self.beside(a, b).is_empty() {
            return Err(format!("no edge joins points {a} and {b}"));
        }
        let (p, q) = (self.point(a), self.point(b));
        let (_, t) = off_segment(at, p, q);
        if t * length(sub(q, p)) < NEAR || (1. - t) * length(sub(q, p)) < NEAR {
            return Err("there is a corner there already".into());
        }
        self.bend(a, b, vec![add(p, mul(sub(q, p), t))]);
        Ok(self.points.len() as u32 - 1)
    }

    /// The edge between `a` and `b` taken through `way` in every face it is an edge of.
    fn bend(&mut self, a: u32, b: u32, way: Vec<P3>) {
        let first = self.points.len() as u32;
        let new: Vec<u32> = (first..first + way.len() as u32).collect();
        self.points.extend(way);
        for r in self.faces.iter_mut().flat_map(Face::rings_mut) {
            let n = r.len();
            for i in 0..n {
                let ends = (r.get(i).copied(), r.get((i + 1) % n).copied());
                let forth = ends == (Some(a), Some(b));
                if forth || ends == (Some(b), Some(a)) {
                    let between: Vec<u32> = if forth { new.clone() } else { new.iter().rev().copied().collect() };
                    r.splice(i + 1..i + 1, between);
                    break;
                }
            }
        }
        let kind = self.kind(a, b);
        if kind != EdgeKind::Hard {
            let along: Vec<u32> = std::iter::once(a).chain(new).chain([b]).collect();
            self.edges
                .extend(along.windows(2).filter_map(|w| if let [a, b] = w { Some(Edge { ends: either(*a, *b), kind }) } else { None }));
        }
    }

    /// The edge between points `a` and `b` made an arc through `via`, of `segments` straight pieces.
    pub fn curve(&mut self, a: u32, b: u32, via: P3, segments: u32) -> Result<(), String> {
        self.arch(&[([a, b], via)], segments)
    }

    /// Each of `edges` made an arc through its place, of `segments` straight pieces, all at once: a face between two of them is
    /// curved with them.
    pub fn arch(&mut self, edges: &[([u32; 2], P3)], segments: u32) -> Result<(), String> {
        let n = segments.clamp(2, super::MAX_SEGMENTS);
        let before: HashSet<[u32; 2]> = self.joins().into_keys().collect();
        // Each arc's corners from end to end, and the way its plane looks.
        let mut arcs: Vec<(Vec<u32>, P3)> = Vec::new();
        for ([a, b], via) in edges {
            if self.beside(*a, *b).is_empty() {
                return Err(format!("no edge joins points {a} and {b}"));
            }
            let (way, normal) = arc(self.point(*a), self.point(*b), *via, n)?;
            let first = self.points.len() as u32;
            self.bend(*a, *b, way);
            arcs.push((std::iter::once(*a).chain(first..first + n - 1).chain([*b]).collect(), normal));
        }
        for i in (0..self.faces.len()).rev() {
            let Some(f) = self.faces.get(i).filter(|f| f.holes.is_empty()) else { continue };
            let origin = |arc: &[u32]| arc.first().map_or([0.; 3], |p| self.point(*p));
            let leaves = |(arc, normal): &(Vec<u32>, P3)| {
                f.ring.iter().any(|p| !arc.contains(p) && dot(*normal, sub(self.point(*p), origin(arc))).abs() > 2. * NEAR)
            };
            let on: Vec<Vec<u32>> = arcs.iter().filter(|a| leaves(a)).filter_map(|(arc, _)| run(&f.ring, arc)).collect();
            match &on[..] {
                [one] => {
                    let (Some(a), Some(b)) = (one.first().copied(), one.last().copied()) else { continue };
                    self.spread(i, a, b);
                }
                [one, two] => self.panel(i, one, two),
                _ => {}
            }
        }
        self.flatten(&(0..self.faces.len()).collect());
        // The faces an arc parts are panels of one surface.
        let along: HashSet<[u32; 2]> = arcs
            .iter()
            .flat_map(|(arc, _)| arc.windows(2))
            .filter_map(|w| if let [a, b] = w { Some(either(*a, *b)) } else { None })
            .collect();
        let new = self.joins().into_iter().filter(|(e, f)| f.len() > 1 && !before.contains(e) && !along.contains(e));
        let soft: Vec<Edge> = new.map(|(ends, _)| Edge { ends, kind: EdgeKind::Soft }).collect();
        self.edges.extend(soft);
        self.tidy();
        self.outward();
        self.sound()
    }

    /// Face `face`, two of whose edges are the arcs `one` and `two`, both as it goes round them, in a panel for each piece of them.
    fn panel(&mut self, face: usize, one: &[u32], two: &[u32]) {
        let Some(f) = self.faces.get(face).cloned() else { return };
        let n = one.len().min(two.len()) - 1;
        let between = |from: Option<&u32>, to: Option<&u32>| -> Vec<u32> {
            let at = f.ring.iter().position(|p| Some(p) == from).unwrap_or_default();
            f.ring.iter().cycle().skip(at + 1).take(f.ring.len()).take_while(|p| Some(*p) != to).copied().collect()
        };
        let (after, before) = (between(one.last(), two.first()), between(two.last(), one.first()));
        self.faces.swap_remove(face);
        for k in 0..n {
            let mut ring = vec![one[k], one[k + 1]];
            if k + 1 == n {
                ring.extend(&after);
            }
            ring.extend([two[n - k - 1], two[n - k]]);
            if k == 0 {
                ring.extend(&before);
            }
            self.faces.push(Face { finish: f.finish.clone(), ..Face::of(ring) });
        }
    }

    /// Face `face`, whose edge from `a` to `b` is bent out of its plane, in triangles: the bend's halves each from the corner
    /// next to its end, and what is left between them.
    fn spread(&mut self, face: usize, a: u32, b: u32) {
        let Some(f) = self.faces.get(face).cloned() else { return };
        let n = f.ring.len();
        let Some((i, j)) = f.ring.iter().position(|p| *p == a).zip(f.ring.iter().position(|p| *p == b)) else { return };
        // The bend runs from the one end to the other the way that has the arc's corners, made last.
        let last = |from: usize| f.ring.get((from + 1) % n).copied().unwrap_or_default();
        let from = if last(i) > last(j) { i } else { j };
        let to = if from == i { j } else { i };
        let at = |k: usize| f.ring.get(k % n).copied().unwrap_or_default();
        let steps = (to + n - from) % n;
        let (before, after) = (at(from + n - 1), at(to + 1));
        let half = steps / 2;
        let mut made: Vec<Vec<u32>> =
            (0..steps).map(|k| vec![if k < half { before } else { after }, at(from + k), at(from + k + 1)]).collect();
        // What lies between the two fans: the bend's middle, and the ring past its ends.
        let rest: Vec<u32> = std::iter::once(at(from + half)).chain((steps + 1..n).map(|k| at(from + k))).collect();
        if rest.len() >= 3 {
            made.push(rest);
        }
        self.faces.swap_remove(face);
        self.faces.extend(made.into_iter().map(|ring| Face { finish: f.finish.clone(), ..Face::of(ring) }));
    }

    /// Face `face` made a dome `height` over it at its middle, in `rings` steps.
    pub fn bulge(&mut self, face: usize, height: f64, rings: u32) -> Result<(), String> {
        let f = self.face(face)?.clone();
        if !f.holes.is_empty() {
            return Err("a face with a hole in it can't be bulged".into());
        }
        if !height.is_finite() || height.abs() < NEAR {
            return Err("a dome has a height".into());
        }
        let normal = self.normal(face);
        let rings = rings.clamp(2, 32);
        let count = f.ring.len() as f64;
        let middle = mul(f.ring.iter().fold([0.; 3], |s, p| add(s, self.point(*p))), 1. / count);
        // Each side in short pieces, so the dome is round along it too.
        let base: Vec<u32> = f.ring.clone();
        let mut layer = base;
        let mut faces = Vec::new();
        let mut soft = Vec::new();
        for k in 1..=rings {
            let (s, c) = (std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(rings)).sin_cos();
            let last = k == rings;
            let next: Vec<u32> = if last {
                self.points.push(add(middle, mul(normal, height)));
                vec![self.points.len() as u32 - 1; layer.len()]
            } else {
                f.ring
                    .iter()
                    .map(|p| {
                        let at = add(add(middle, mul(sub(self.point(*p), middle), c)), mul(normal, height * s));
                        self.points.push(at);
                        self.points.len() as u32 - 1
                    })
                    .collect()
            };
            let n = layer.len();
            for i in 0..n {
                let at = |l: &[u32], i: usize| l.get(i % n).copied().unwrap_or_default();
                let (a, b, c, d) = (at(&layer, i), at(&layer, i + 1), at(&next, i + 1), at(&next, i));
                let ring = if last { vec![a, b, c] } else { vec![a, b, c, d] };
                faces.push(Face { finish: f.finish.clone(), ..Face::of(ring) });
                soft.push(either(a, d));
                if k > 1 {
                    soft.push(either(a, b));
                }
            }
            layer = next;
        }
        self.faces.swap_remove(face);
        let from = self.faces.len();
        self.faces.extend(faces);
        self.edges.extend(soft.into_iter().map(|ends| Edge { ends, kind: EdgeKind::Soft }));
        let new = (from..self.faces.len()).collect();
        self.flatten(&new);
        self.tidy();
        self.outward();
        self.sound()
    }

    /// Edges cut off: at `size` along the faces beside where `segments` is 1 (a chamfer), else rounded to a radius of `size` in
    /// that many panels. An edge that goes in is filled instead.
    pub fn fillet(&mut self, edges: &[[u32; 2]], size: f64, segments: u32) -> Result<(), String> {
        if !self.closed() {
            return Err("only a solid's edges are rounded: close it first".into());
        }
        if !size.is_finite() || size < NEAR {
            return Err("an edge is rounded by some distance".into());
        }
        let (mut off, mut fill) = (Vec::new(), Vec::new());
        for &[a, b] in edges {
            let &[f, g] = &self.beside(a, b)[..] else { return Err(format!("no edge joins points {a} and {b}")) };
            let forth = self.faces.get(f).is_some_and(|f| f.edges().any(|e| e == (a, b)));
            let (a, b) = if forth { (a, b) } else { (b, a) };
            let (p, q) = (self.point(a), self.point(b));
            let along = unit(sub(q, p));
            let (nf, ng) = (self.normal(f), self.normal(g));
            // Into each face from the edge, square to it.
            let (df, dg) = (cross(nf, along), cross(along, ng));
            let turn = dot(df, dg).clamp(-1., 1.);
            if turn < -0.9999 {
                continue;
            }
            let convex = dot(dg, nf) < 0.;
            let half = turn.acos() / 2.;
            let reach = if segments <= 1 { size } else { size / half.tan() };
            let inward = unit(add(df, dg));
            // Its section, from the edge's own place: across the faces' cut, and over to the far side of it.
            let mut section: Vec<P3> = Vec::new();
            if segments <= 1 {
                section.extend([mul(df, reach), mul(dg, reach)]);
            } else {
                let centre = mul(inward, size / half.sin());
                let (from, to) = (sub(mul(df, reach), centre), sub(mul(dg, reach), centre));
                let whole = std::f64::consts::PI - 2. * half;
                let steps = segments.min(64);
                section.extend((0..=steps).map(|k| {
                    let t = whole * f64::from(k) / f64::from(steps);
                    let share = |x: f64| x.sin() / whole.sin();
                    // Halfway round when the faces are nearly level, where the sine says nothing.
                    let spoke = if whole.sin() < 1e-9 { from } else { add(mul(from, share(whole - t)), mul(to, share(t))) };
                    add(centre, spoke)
                }));
            }
            let over = mul(inward, if convex { -size } else { 0. });
            if convex {
                section.extend([add(mul(dg, reach), over), add(mul(df, reach), over)]);
            } else {
                section.push([0.; 3]);
            }
            let finish = self.faces.get(f).and_then(|f| f.finish.clone());
            let ends = [(a, p, -1.), (b, q, 1.)].map(|(i, at, sign)| {
                let stop = (0..self.faces.len()).filter(|k| *k != f && *k != g);
                let stop = stop.filter(|k| self.faces.get(*k).is_some_and(|f| f.ring.contains(&i)));
                let stop = stop.map(|k| self.normal(k)).max_by(|a, b| dot(*a, along).abs().total_cmp(&dot(*b, along).abs()));
                let stop = stop.filter(|n| dot(*n, along).abs() > 0.05);
                // Past an end where the body stops, so nothing is left standing there; no further where it goes on.
                let past = stop.is_some_and(|n| dot(n, along) * sign > 0.);
                let extra = if convex && past { mul(along, sign * (size + 1.)) } else { [0.; 3] };
                section
                    .iter()
                    .map(|s| {
                        let c = add(at, *s);
                        let slid = stop.map_or(0., |n| dot(sub(at, c), n) / dot(n, along));
                        add(add(c, mul(along, slid)), extra)
                    })
                    .collect::<Vec<P3>>()
            });
            let n = section.len() as u32;
            let mut tool = Polyhedron { points: ends.concat(), ..Polyhedron::default() };
            tool.faces.push(Face::of((0..n).rev().collect()));
            tool.faces.push(Face::of((n..2 * n).collect()));
            tool.faces.extend((0..n).map(|i| Face::of(vec![i, (i + 1) % n, n + (i + 1) % n, n + i])));
            tool.faces.iter_mut().for_each(|f| f.finish.clone_from(&finish));
            tool.outward();
            if convex { off.push(tool) } else { fill.push(tool) }
        }
        if off.is_empty() && fill.is_empty() {
            return Err("its faces lie in one plane there: there is no edge to round".into());
        }
        let mut out = self.clone();
        for (tools, op) in [(off, csg::Operation::Subtract), (fill, csg::Operation::Union)] {
            for tool in tools {
                out = out.combined(&tool, op)?;
            }
        }
        if segments > 1 {
            out.smooth(SMOOTH.min(180. / f64::from(segments.max(2)) + 1.).max(12.));
        }
        *self = out;
        self.sound()
    }

    /// This body and `other` as one solid: joined, one cut from the other, or what they share.
    pub fn combined(&self, other: &Polyhedron, op: csg::Operation) -> Result<Polyhedron, String> {
        if !self.closed() || !other.closed() {
            return Err("only solids are combined, and one of these isn't closed: Check and Solidify it first".into());
        }
        let mut finishes: Vec<Option<String>> = Vec::new();
        let mut tag = |finish: &Option<String>| match finishes.iter().position(|f| f == finish) {
            Some(i) => i,
            None => {
                finishes.push(finish.clone());
                finishes.len() - 1
            }
        };
        let mut lay = |body: &Polyhedron| -> (Vec<[P3; 3]>, Vec<usize>) {
            let of: Vec<usize> = body.faces.iter().map(|f| tag(&f.finish)).collect();
            body.triangles().into_iter().map(|(t, f)| (t, of.get(f).copied().unwrap_or_default())).unzip()
        };
        let ((a, a_tags), (b, b_tags)) = (lay(self), lay(other));
        let made = csg::operate(&a, &b, op, &mut csg::Meter::default())?;
        let from = |tags: &[usize], sources: &[usize]| -> Vec<usize> {
            sources.iter().map(|s| tags.get(*s).copied().unwrap_or_default()).collect()
        };
        let mut tags = from(&a_tags, &made.target_sources);
        tags.extend(from(&b_tags, &made.operator_sources));
        let mut tris = made.target;
        tris.extend(made.operator);
        if tris.is_empty() {
            return Err("nothing would be left of it".into());
        }
        let mut out = Polyhedron::of_triangles(&tris, &tags, &finishes)?;
        out.like(&[self, other]);
        out.sound()?;
        Ok(out)
    }

    /// Its edges shown as those of `sources` they lie on.
    fn like(&mut self, sources: &[&Polyhedron]) {
        let quiet: Vec<(P3, P3, EdgeKind)> =
            sources.iter().flat_map(|s| s.edges.iter().map(|e| (s.point(e.ends[0]), s.point(e.ends[1]), e.kind))).collect();
        if quiet.is_empty() {
            return;
        }
        let joins = self.joins();
        if quiet.len().saturating_mul(joins.len()) > 50_000_000 {
            return self.smooth(SMOOTH);
        }
        let shown = joins.keys().filter_map(|&[a, b]| {
            let (p, q) = (self.point(a), self.point(b));
            let on = |x: P3, a: P3, b: P3| off_segment(x, a, b).0 < 4. * NEAR;
            let kind = quiet.iter().find(|(a, b, _)| on(p, *a, *b) && on(q, *a, *b))?.2;
            Some(Edge { ends: [a, b], kind })
        });
        self.edges = shown.collect();
    }

    /// Every edge whose faces turn from each other by less than `degrees` made soft.
    pub fn smooth(&mut self, degrees: f64) {
        let least = degrees.to_radians().cos();
        let normals: Vec<P3> = (0..self.faces.len()).map(|i| self.normal(i)).collect();
        let normal = |i: usize| normals.get(i).copied().unwrap_or_default();
        let known = self.kinds();
        for (ends, faces) in self.joins() {
            if let [a, b] = faces[..]
                && !known.contains_key(&ends)
                && dot(normal(a), normal(b)) > least
            {
                self.edges.push(Edge { ends, kind: EdgeKind::Soft });
            }
        }
        self.edges.sort_by_key(|e| e.ends);
    }

    /// How edges show; all of them where none is named.
    pub fn show(&mut self, edges: Option<&[[u32; 2]]>, kind: EdgeKind) -> Result<(), String> {
        let joins = self.joins();
        let which: HashSet<[u32; 2]> = match edges {
            Some(e) => e.iter().map(|[a, b]| either(*a, *b)).collect(),
            None => joins.keys().copied().collect(),
        };
        if let Some([a, b]) = which.iter().find(|e| !joins.contains_key(*e)) {
            return Err(format!("no edge joins points {a} and {b}"));
        }
        self.edges.retain(|e| !which.contains(&e.ends));
        if kind != EdgeKind::Hard {
            self.edges.extend(which.into_iter().map(|ends| Edge { ends, kind }));
        }
        self.edges.sort_by_key(|e| e.ends);
        Ok(())
    }

    /// Face `face` parted along `line`, which ends on its edges or, `closed`, goes round inside it.
    pub fn divide(&mut self, face: usize, line: &[P3], closed: bool) -> Result<(), String> {
        let f = self.face(face)?.clone();
        let normal = self.normal(face);
        let on = f.ring.first().map(|p| self.point(*p)).unwrap_or_default();
        let first = self.points.len() as u32;
        self.points.extend(line.iter().map(|p| sub(*p, mul(normal, dot(sub(*p, on), normal)))));
        let new: Vec<u32> = (first..self.points.len() as u32).collect();
        let mut drawn: Vec<(u32, u32)> = new.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b)) } else { None }).collect();
        if closed && let (Some(a), Some(b)) = (new.last(), new.first()) {
            drawn.push((*a, *b));
        }
        let parts = self
            .parted(&f, &drawn, normal)
            .filter(|parts| parts.len() > 1)
            .ok_or("the line doesn't part the face: end it on the face's edges, or close it inside")?;
        self.faces.swap_remove(face);
        self.faces.extend(parts.into_iter().map(|(ring, holes)| Face { ring, holes, finish: f.finish.clone() }));
        // Where the line ends on an edge, the face beside has a corner there too.
        for p in new {
            let at = self.point(p);
            let split = self
                .joins()
                .into_keys()
                .find(|&[a, b]| a != p && b != p && off_segment(at, self.point(a), self.point(b)).0 < NEAR && self.beside(a, b).len() == 1);
            if let Some([a, b]) = split {
                for r in self.faces.iter_mut().flat_map(Face::rings_mut) {
                    let n = r.len();
                    if let Some(i) = (0..n).find(|&i| {
                        let ends = (r.get(i).copied(), r.get((i + 1) % n).copied());
                        ends == (Some(a), Some(b)) || ends == (Some(b), Some(a))
                    }) {
                        r.insert(i + 1, p);
                    }
                }
            }
        }
        self.weld_near();
        self.sound()
    }

    /// Points at one place made one.
    fn weld_near(&mut self) {
        let mut at: HashMap<[i64; 3], u32> = HashMap::new();
        let same: Vec<u32> =
            (0..self.points.len() as u32).map(|i| *at.entry(self.point(i).map(|v| (v / NEAR).round() as i64)).or_insert(i)).collect();
        for p in self.faces.iter_mut().flat_map(Face::rings_mut).flatten() {
            *p = same.get(*p as usize).copied().unwrap_or(*p);
        }
        self.tidy();
    }

    /// Faces taken away: what closed is a skin.
    pub fn remove_faces(&mut self, which: &[usize]) -> Result<(), String> {
        for &i in which {
            self.face(i)?;
        }
        let gone: HashSet<usize> = which.iter().copied().collect();
        let mut i = 0;
        self.faces.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        self.tidy();
        self.sound()
    }

    /// Corner `p` taken away: the faces it was of go on without it, and a solid is closed where it stood.
    pub fn remove_point(&mut self, p: u32) -> Result<(), String> {
        if !self.faces.iter().flat_map(Face::rings).flatten().any(|q| *q == p) {
            return Err(format!("there is no point {p}"));
        }
        let solid = self.closed();
        let touched: HashSet<u32> =
            self.faces.iter().flat_map(Face::edges).filter(|(a, b)| *a == p || *b == p).map(|(a, b)| if a == p { b } else { a }).collect();
        self.faces.iter_mut().flat_map(Face::rings_mut).for_each(|r| r.retain(|q| *q != p));
        for f in &mut self.faces {
            f.holes.retain(|h| h.len() >= 3);
        }
        self.faces.retain(|f| f.ring.len() >= 3);
        // Two faces left back to back are nothing.
        self.faces.retain({
            let rims: Vec<HashSet<u32>> = self.faces.iter().map(|f| f.ring.iter().copied().collect()).collect();
            move |f| f.ring.len() != 3 || rims.iter().filter(|r| r.len() == 3 && f.ring.iter().all(|p| r.contains(p))).count() == 1
        });
        if self.faces.is_empty() {
            return Err("nothing would be left of it".into());
        }
        if solid {
            self.cap()?;
        }
        self.settle(&touched)
    }

    /// Every opening in a skin covered with faces: one where its edge is flat, as many as it takes where it isn't.
    pub fn cap(&mut self) -> Result<usize, String> {
        let rims = self.rims();
        let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        // Back along the rim, so the cover runs the other way from the faces beside.
        rims.iter().for_each(|&(a, b)| next.entry(b).or_default().push(a));
        let before = self.faces.len();
        let mut covers = HashSet::new();
        for (_, start) in rims {
            let mut ring = Vec::new();
            let mut at = start;
            while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
                ring.push(at);
                // A loop that meets itself is two.
                if let Some(k) = ring.iter().position(|p| *p == to) {
                    let round = ring.split_off(k);
                    if round.len() >= 3 {
                        covers.insert(self.faces.len());
                        self.faces.push(Face::of(round));
                    }
                }
                at = to;
            }
            if !ring.is_empty() {
                return Err("its open edge doesn't close on itself: it can't be covered".into());
            }
        }
        let made = self.faces.len() - before;
        self.flatten(&covers);
        Ok(made)
    }

    /// A solid made of it where it can be: its corners at one place joined, its faces turned to run the same way, its openings
    /// covered. Says how many faces were turned and how many added.
    pub fn solidify(&mut self) -> Result<(usize, usize), String> {
        self.weld_near();
        let turned = self.align();
        let added = self.cap()?;
        self.outward();
        self.sound()?;
        if !self.closed() {
            return Err("it still has an open edge: more than two faces meet there".into());
        }
        Ok((turned, added))
    }

    /// Each face turned to run as those beside it do, from the first of each piece on: how many were turned.
    fn align(&mut self) -> usize {
        let joins = self.joins();
        let mut near: BTreeMap<usize, Vec<(usize, [u32; 2])>> = BTreeMap::new();
        for (e, f) in &joins {
            if let [a, b] = f[..] {
                near.entry(a).or_default().push((b, *e));
                near.entry(b).or_default().push((a, *e));
            }
        }
        let forth = |f: Option<&Face>, [a, b]: [u32; 2]| f.is_some_and(|f| f.edges().any(|e| e == (a, b)));
        let mut turn: Vec<Option<bool>> = vec![None; self.faces.len()];
        let mut turned = 0;
        for first in 0..self.faces.len() {
            if turn.get(first).copied().flatten().is_some() {
                continue;
            }
            let mut piece = Vec::new();
            let mut left = vec![(first, false)];
            while let Some((i, over)) = left.pop() {
                let Some(state) = turn.get_mut(i).filter(|t| t.is_none()) else { continue };
                *state = Some(over);
                piece.push((i, over));
                for &(j, e) in near.get(&i).into_iter().flatten() {
                    let same = forth(self.faces.get(i), e) == forth(self.faces.get(j), e);
                    left.push((j, over != same));
                }
            }
            // As few turned as will do.
            let over = piece.iter().filter(|(_, t)| *t).count();
            let most = over * 2 > piece.len();
            for (i, over) in piece {
                if over != most
                    && let Some(f) = self.faces.get_mut(i)
                {
                    f.rings_mut().for_each(|r| r.reverse());
                    turned += 1;
                }
            }
        }
        turned
    }

    /// The outline of face `face` on its own plane, for drawing on it: where the plane is and its two axes.
    pub fn plane(&self, face: usize) -> Option<(P3, [P3; 2])> {
        let f = self.faces.get(face)?;
        Some((f.ring.first().map(|p| self.point(*p))?, axes(self.normal(face))))
    }
}
