//! What lies in one plane put back together: triangles into a body's faces, and faces beside each other into one.

use super::Face;
use super::NEAR;
use super::Polyhedron;
use super::axes;
use super::either;
use super::length;
use super::off_segment;
use super::sides;
use crate::geom;
use crate::geom::P2;
use crate::view3d::P3;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::sub;
use crate::view3d::unit;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;

/// Faces that turn from each other by less than this are in one plane: the cosine of half a degree.
const LEVEL: f64 = 0.999_96;

/// Points as they come, those within [`NEAR`] of one another one.
#[derive(Default)]
struct Welder {
    points: Vec<P3>,
    cells: HashMap<[i64; 3], Vec<u32>>,
}

impl Welder {
    fn place(&mut self, p: P3) -> u32 {
        let cell = p.map(|v| (v / NEAR).floor() as i64);
        for (x, y, z) in (0..27).map(|k| (k / 9 - 1, k / 3 % 3 - 1, k % 3 - 1)) {
            let near = self.cells.get(&[cell[0] + x, cell[1] + y, cell[2] + z]).into_iter().flatten();
            for &i in near {
                if self.points.get(i as usize).is_some_and(|q| length(sub(*q, p)) < NEAR) {
                    return i;
                }
            }
        }
        let i = self.points.len() as u32;
        self.points.push(p);
        self.cells.entry(cell).or_default().push(i);
        i
    }
}

/// Points in the cells of a grid, for finding those that lie on a line.
struct Grid<'a> {
    points: &'a [P3],
    side: f64,
    cells: HashMap<[i64; 3], Vec<u32>>,
}

impl<'a> Grid<'a> {
    fn of(points: &'a [P3], which: impl Iterator<Item = u32>) -> Grid<'a> {
        let which: Vec<u32> = which.collect();
        let at = |i: u32| points.get(i as usize).copied().unwrap_or_default();
        let (lo, hi) = which.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), &i| {
            let p = at(i);
            (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
        });
        let across = if which.is_empty() { 0. } else { length(sub(hi, lo)) };
        let side = (across / (which.len() as f64).sqrt().clamp(1., 64.)).max(1.);
        let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        for i in which {
            cells.entry(at(i).map(|v| (v / side).floor() as i64)).or_default().push(i);
        }
        Grid { points, side, cells }
    }

    /// The points that lie on the segment from `a` to `b` between its ends, in order along it.
    fn along(&self, a: u32, b: u32) -> Vec<u32> {
        let at = |i: u32| self.points.get(i as usize).copied().unwrap_or_default();
        let (p, q) = (at(a), at(b));
        let way = sub(q, p);
        let steps = (2. * length(way) / self.side).ceil().max(1.);
        let reach = self.side / 4. + 2. * NEAR;
        let mut seen: HashSet<[i64; 3]> = HashSet::new();
        let mut on: Vec<(f64, u32)> = Vec::new();
        for k in 0..=steps as usize {
            let t = k as f64 / steps;
            let here: P3 = std::array::from_fn(|i| p[i] + way[i] * t);
            let [lo, hi] = [-reach, reach].map(|r| here.map(|v| ((v + r) / self.side).floor() as i64));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        if !seen.insert([x, y, z]) {
                            continue;
                        }
                        for &i in self.cells.get(&[x, y, z]).into_iter().flatten().filter(|&&i| i != a && i != b) {
                            let (off, t) = off_segment(at(i), p, q);
                            if off < 1.5 * NEAR && t > 0. && t < 1. {
                                on.push((t, i));
                            }
                        }
                    }
                }
            }
        }
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        on.into_iter().map(|(_, i)| i).collect()
    }
}

/// Edges once each way cancelled: what is left goes round what they bound together.
fn net(edges: impl Iterator<Item = (u32, u32)>) -> Vec<(u32, u32)> {
    let mut net: BTreeMap<[u32; 2], i32> = BTreeMap::new();
    for (a, b) in edges.filter(|(a, b)| a != b) {
        *net.entry(either(a, b)).or_default() += if a < b { 1 } else { -1 };
    }
    net.into_iter().filter(|(_, n)| *n != 0).map(|([a, b], n)| if n > 0 { (a, b) } else { (b, a) }).collect()
}

/// A triangle by its size: twice its area, its place in the list, its points, the way it looks and its corners.
type Weighed = (f64, usize, [u32; 3], P3, [P3; 3]);

/// A face's corners round it, and round each of its holes.
type Outline = (Vec<u32>, Vec<Vec<u32>>);

/// The faces `edges` go round in the plane `normal` stands on, the inside to the left of each: the outlines, with their holes.
/// None where they don't close.
fn trace(points: &[P3], edges: &[(u32, u32)], normal: P3) -> Option<Vec<Outline>> {
    let origin = edges.first().and_then(|(a, _)| points.get(*a as usize)).copied()?;
    let [u, v] = axes(normal);
    let flat = |i: u32| {
        let d = sub(points.get(i as usize).copied().unwrap_or_default(), origin);
        P2(dot(d, u), dot(d, v))
    };
    let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(a, b) in edges {
        out.entry(a).or_default().push(b);
    }
    let mut rings: Vec<(f64, Vec<u32>, Vec<P2>)> = Vec::new();
    for &(start, first) in edges {
        let Some(k) = out.get(&start).and_then(|to| to.iter().position(|&b| b == first)) else { continue };
        let mut ring = vec![start];
        let (mut from, mut at) = (start, first);
        out.get_mut(&start)?.remove(k);
        loop {
            // The next edge is the first met going round this corner clockwise from the way back; back on the first corner, the
            // first edge is one of them.
            let here = flat(at);
            let back = flat(from) - here;
            let turn = |to: u32| {
                let w = flat(to) - here;
                let t = back.cross(w).atan2(back.dot(w));
                if t < -1e-12 { -t } else { std::f64::consts::TAU - t }
            };
            let next = out.get(&at).into_iter().flatten().enumerate().map(|(k, &b)| (turn(b), Some(k)));
            let next = next.chain((at == start).then(|| (turn(first), None))).min_by(|a, b| a.0.total_cmp(&b.0));
            let Some(k) = next?.1 else { break };
            ring.push(at);
            from = at;
            at = out.get_mut(&at)?.remove(k);
        }
        let shape: Vec<P2> = ring.iter().map(|&i| flat(i)).collect();
        let area = geom::area(&shape);
        if ring.len() >= 3 && area.abs() > NEAR * NEAR {
            rings.push((area, ring, shape));
        }
    }
    rings.sort_by(|a, b| b.0.total_cmp(&a.0));
    let split = rings.iter().position(|r| r.0 < 0.).unwrap_or(rings.len());
    let (outer, holes) = rings.split_at(split);
    let mut faces: Vec<(Vec<u32>, Vec<Vec<u32>>)> = outer.iter().map(|(_, r, _)| (r.clone(), Vec::new())).collect();
    for (_, hole, shape) in holes {
        // A place just inside the face, beside the hole: the smallest outline round it is the one it is in.
        let (a, b) = geom::ring_edges(shape).max_by(|a, b| a.0.dist(a.1).total_cmp(&b.0.dist(b.1)))?;
        let beside = (a + b) * 0.5 + (b - a).unit().perp() * (a.dist(b) * 0.01).min(5. * NEAR);
        let k = outer.iter().rposition(|(_, _, o)| geom::contains(o, beside))?;
        faces.get_mut(k)?.1.push(hole.clone());
    }
    Some(faces)
}

/// Planes triangles were found to lie in, by which way they look.
#[derive(Default)]
struct Planes {
    all: Vec<(P3, f64, usize)>,
    cells: HashMap<[i32; 3], Vec<usize>>,
}

impl Planes {
    /// The plane all of `t` lies in, facing as it does and tagged as it is; a new one where there is none.
    fn of(&mut self, t: &[P3; 3], normal: P3, tag: usize) -> usize {
        let cell = normal.map(|v| (v * 50.).round() as i32);
        for (x, y, z) in (0..27).map(|k| (k / 9 - 1, k / 3 % 3 - 1, k % 3 - 1)) {
            for &i in self.cells.get(&[cell[0] + x, cell[1] + y, cell[2] + z]).into_iter().flatten() {
                let Some((n, w, own)) = self.all.get(i) else { continue };
                if *own == tag && dot(*n, normal) > LEVEL && t.iter().all(|p| (dot(*n, *p) - w).abs() < 2. * NEAR) {
                    return i;
                }
            }
        }
        self.all.push((normal, dot(normal, t[0]), tag));
        self.cells.entry(cell).or_default().push(self.all.len() - 1);
        self.all.len() - 1
    }
}

impl Polyhedron {
    /// A body of `tris`, those in one plane and of one tag made one face: a mesh, or what cutting solids leaves. `tags` says
    /// which of `finishes` each is in. Corners within [`NEAR`] are one, and an edge is parted where a corner lies on it, so the
    /// body closes if the mesh did.
    pub fn of_triangles(tris: &[[P3; 3]], tags: &[usize], finishes: &[Option<String>]) -> Result<Polyhedron, String> {
        if tris.len() > super::MAX_FACES * 4 {
            return Err(format!("it has {} triangles, too many to make a body of", tris.len()));
        }
        if tris.iter().flatten().flatten().any(|v| !v.is_finite() || v.abs() > crate::model::MAX_COORD) {
            return Err("a corner isn't a place in the model".into());
        }
        // Near its own middle, so a body far from the origin has planes as exact as any.
        let origin = tris.first().map_or([0.; 3], |t| t[0]);
        let mut welder = Welder::default();
        let mut sized: Vec<Weighed> = Vec::with_capacity(tris.len());
        for (i, t) in tris.iter().enumerate() {
            let own = t.map(|p| sub(p, origin));
            let [a, b, c] = own.map(|p| welder.place(p));
            let normal = cross(sub(own[1], own[0]), sub(own[2], own[0]));
            let longest = [(0, 1), (1, 2), (2, 0)].map(|(i, j)| length(sub(own[j], own[i]))).into_iter().fold(0., f64::max);
            // One thinner than a corner's place: the edges beside it are parted at its corners instead.
            if a != b && b != c && c != a && length(normal) > longest * NEAR {
                sized.push((length(normal), i, [a, b, c], unit(normal), own));
            }
        }
        sized.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut planes = Planes::default();
        let mut groups: Vec<Vec<(u32, u32)>> = Vec::new();
        for (_, i, t, normal, own) in &sized {
            let plane = planes.of(own, *normal, tags.get(*i).copied().unwrap_or_default());
            if plane == groups.len() {
                groups.push(Vec::new());
            }
            if let Some(g) = groups.get_mut(plane) {
                g.extend(sides(t));
            }
        }
        let points = welder.points;
        let whole: HashSet<(u32, u32)> = groups.iter().flatten().copied().collect();
        let grid = Grid::of(&points, 0..points.len() as u32);
        let mut out = Polyhedron::default();
        for (group, (normal, _, tag)) in groups.iter().zip(&planes.all) {
            let mut parted = Vec::with_capacity(group.len());
            for &(a, b) in group {
                part(&grid, a, b, whole.contains(&(b, a)), &mut parted);
            }
            let faces = trace(&points, &net(parted.into_iter()), *normal).ok_or("its faces don't close: it isn't a surface")?;
            let finish = finishes.get(*tag).cloned().flatten();
            out.faces.extend(faces.into_iter().map(|(ring, holes)| Face { ring, holes, finish: finish.clone() }));
        }
        out.points = points.into_iter().map(|p| crate::view3d::add(p, origin)).collect();
        out.straighten();
        Ok(out)
    }

    /// Corners that no face turns at taken out of the edges they lie on, and what is left with nothing in it gone.
    pub(super) fn straighten(&mut self) {
        let mut on: BTreeMap<u32, Vec<(usize, usize)>> = BTreeMap::new();
        let mut rings: Vec<Vec<Vec<u32>>> = self.faces.iter().map(|f| f.rings().cloned().collect()).collect();
        for (f, r) in rings.iter().enumerate() {
            for (k, ring) in r.iter().enumerate() {
                ring.iter().for_each(|&p| on.entry(p).or_default().push((f, k)));
            }
        }
        for (p, places) in on {
            let mut line: Option<[u32; 2]> = None;
            let straight = places.iter().all(|&(f, k)| {
                let Some(ring) = rings.get(f).and_then(|r| r.get(k)) else { return false };
                let n = ring.len();
                let at = |i: usize| ring.get(i % n).copied().unwrap_or_default();
                let Some(i) = ring.iter().position(|&q| q == p) else { return true };
                let ends = either(at(i + n - 1), at(i + 1));
                n >= 3
                    && *line.get_or_insert(ends) == ends
                    && ring.iter().filter(|&&q| q == p).count() == 1
                    && (ends[0] == ends[1] || off_segment(self.point(p), self.point(ends[0]), self.point(ends[1])).0 < NEAR / 2.)
            });
            if straight {
                for (f, k) in places {
                    if let Some(ring) = rings.get_mut(f).and_then(|r| r.get_mut(k)) {
                        ring.retain(|&q| q != p);
                        ring.dedup();
                    }
                }
                // The edge that is whole again shows as its parts did.
                if let Some([a, b]) = line {
                    let kind = self.kind(a, p);
                    if kind != super::EdgeKind::Hard && kind == self.kind(p, b) && a != b {
                        self.edges.push(super::Edge { ends: [a, b], kind });
                    }
                }
            }
        }
        for (f, r) in self.faces.iter_mut().zip(rings) {
            let mut r = r.into_iter();
            f.ring = r.next().unwrap_or_default();
            f.holes = r.collect();
        }
        self.tidy();
    }

    /// The faces of each group made one, less where they fold back over each other; a group that doesn't make a face stays as
    /// it is. They lie in one plane, whichever way they look.
    pub(super) fn join_faces(&mut self, groups: Vec<Vec<usize>>) {
        let mut gone: HashSet<usize> = HashSet::new();
        let mut made = Vec::new();
        for group in groups.into_iter().filter(|g| g.len() > 1) {
            let of = |i: &usize| self.faces.get(*i);
            let whole = group.iter().filter_map(of).fold([0.; 3], |sum, f| crate::view3d::add(sum, self.area_vector(f)));
            let edges: Vec<(u32, u32)> = group.iter().filter_map(of).flat_map(Face::edges).collect();
            let grid = Grid::of(&self.points, edges.iter().map(|(a, _)| *a));
            let mut parted = Vec::with_capacity(edges.len());
            edges.iter().for_each(|&(a, b)| part(&grid, a, b, false, &mut parted));
            let Some(faces) = trace(&self.points, &net(parted.into_iter()), unit(whole)) else { continue };
            let finish = group.first().and_then(of).and_then(|f| f.finish.clone());
            made.extend(faces.into_iter().map(|(ring, holes)| Face { ring, holes, finish: finish.clone() }));
            gone.extend(group);
        }
        let mut i = 0;
        self.faces.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
        self.faces.extend(made);
    }

    /// What lines `drawn` on face `f` part it into; none where they don't close with its edges.
    pub(super) fn parted(&self, f: &Face, drawn: &[(u32, u32)], normal: P3) -> Option<Vec<Outline>> {
        let edges: Vec<(u32, u32)> = f.edges().chain(drawn.iter().copied()).collect();
        let grid = Grid::of(&self.points, edges.iter().flat_map(|(a, b)| [*a, *b]).collect::<HashSet<u32>>().into_iter());
        let mut parted = Vec::new();
        f.edges().for_each(|(a, b)| part(&grid, a, b, false, &mut parted));
        let rim = parted.len();
        drawn.iter().for_each(|&(a, b)| part(&grid, a, b, false, &mut parted));
        // A line has the face on both sides of it.
        let back: Vec<(u32, u32)> = parted.iter().skip(rim).map(|&(a, b)| (b, a)).collect();
        parted.extend(back);
        // A place on a corner is that corner.
        let place = |p: u32| {
            let near = |q: &u32| length(sub(self.point(*q), self.point(p))) < NEAR;
            f.rings().flatten().copied().find(near).unwrap_or(p)
        };
        let edges: Vec<(u32, u32)> = parted.into_iter().map(|(a, b)| (place(a), place(b))).filter(|(a, b)| a != b).collect();
        trace(&self.points, &edges, normal)
    }

    /// Whether faces `i` and `j` lie in one plane, looking the same way or, where `folded`, either.
    pub(super) fn level(&self, i: usize, j: usize, folded: bool) -> bool {
        let (a, b) = (self.normal(i), self.normal(j));
        let turn = dot(a, b);
        let Some([f, g]) = self.faces.get(i).zip(self.faces.get(j)).map(|(f, g)| [f, g]) else { return false };
        let Some(on) = f.ring.first().map(|p| self.point(*p)) else { return false };
        (if folded { turn.abs() } else { turn }) > LEVEL && g.rings().flatten().all(|p| dot(a, sub(self.point(*p), on)).abs() < 2. * NEAR)
    }

    /// Faces beside each other in one plane and one finish made one, and the corners that leaves on straight edges gone.
    pub fn merge(&mut self) {
        let mut root: Vec<usize> = (0..self.faces.len()).collect();
        fn top(root: &mut [usize], mut i: usize) -> usize {
            while let Some(&up) = root.get(i).filter(|&&up| up != i) {
                let over = root.get(up).copied().unwrap_or(up);
                if let Some(r) = root.get_mut(i) {
                    *r = over;
                }
                i = over;
            }
            i
        }
        for faces in self.joins().into_values() {
            if let &[a, b] = &faces[..]
                && a != b
                && self.faces.get(a).map(|f| &f.finish) == self.faces.get(b).map(|f| &f.finish)
                && self.level(a, b, false)
            {
                let (x, y) = (top(&mut root, a), top(&mut root, b));
                if let Some(r) = root.get_mut(x.max(y)) {
                    *r = x.min(y);
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..root.len() {
            groups.entry(top(&mut root, i)).or_default().push(i);
        }
        self.join_faces(groups.into_values().collect());
        self.straighten();
    }

    /// Those of `faces` with a corner off their plane parted into flat ones, as few as they make.
    pub(super) fn flatten(&mut self, faces: &HashSet<usize>) {
        let mut bent: Vec<usize> = faces
            .iter()
            .copied()
            .filter(|&i| {
                let normal = self.normal(i);
                let Some(f) = self.faces.get(i) else { return false };
                let on = f.ring.first().map(|p| self.point(*p)).unwrap_or_default();
                f.rings().flatten().any(|p| dot(normal, sub(self.point(*p), on)).abs() > 2. * NEAR)
            })
            .collect();
        bent.sort_unstable_by(|a, b| b.cmp(a));
        for i in bent {
            let Some(f) = self.faces.get(i).cloned() else { continue };
            let Ok(tris) = self.face_places(&f) else { continue };
            let mut own = Polyhedron { points: self.points.clone(), ..Polyhedron::default() };
            own.faces = tris.into_iter().map(|t| Face { ring: t.to_vec(), holes: Vec::new(), finish: f.finish.clone() }).collect();
            own.merge_in_place();
            self.faces.swap_remove(i);
            self.faces.append(&mut own.faces);
        }
    }

    /// [`merge`](Self::merge), the points kept as they are numbered.
    fn merge_in_place(&mut self) {
        let points = std::mem::take(&mut self.points);
        let mut done = false;
        while !done {
            done = true;
            self.points.clone_from(&points);
            let pair = self.joins().into_values().find(|f| matches!(f[..], [a, b] if a != b && self.level(a, b, false)));
            if let Some(pair) = pair {
                let before = self.faces.len();
                self.join_faces(vec![pair]);
                done = self.faces.len() >= before;
            }
        }
        self.points = points;
    }
}

/// The edge from `a` to `b` in the parts the points on it make; whole where `kept`, its other side running back along it whole.
fn part(grid: &Grid, a: u32, b: u32, kept: bool, out: &mut Vec<(u32, u32)>) {
    let mut from = a;
    if !kept {
        for p in grid.along(a, b) {
            out.push((from, p));
            from = p;
        }
    }
    out.push((from, b));
}
