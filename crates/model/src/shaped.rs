//! A shaped top (a floor's, a flat roof's, a toposolid's: `Floor::shape`) worked out once for what it is made of: its
//! triangulation in plan, its corners where they lie, its planes and their convex pieces, and which piece lies over a place.
//! A command, its check, the drawing after it and each move of the cursor over it ask for the same ones, and a survey's
//! thousands of points take tens of milliseconds to triangulate and more to search.
//!
//! What the model keeps of them ([`Kept`]) its copies share, found by all they are made of, bit for bit: an outline, holes,
//! points and split lines for a triangulation, and with their heights for a top, so a point raised triangulates nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::geom::{self, P2};
use crate::model::{Floor, Slope, TOL, solid};
use crate::triangulation::{self, Triangulation};
use crate::walls::Plane;

/// A piece of a top in plan, counter-clockwise, with the plane it lies in.
pub type Piece = (Vec<P2>, Plane);

/// A top's convex pieces, and those near each cell of a grid over them, in order.
#[derive(Debug, Default)]
struct Pieces {
    faces: Vec<Piece>,
    from: P2,
    /// A cell's side, mm; and how many cells lie east.
    side: f64,
    wide: usize,
    cells: Vec<Vec<u32>>,
}

/// The most cells a grid has.
const CELLS: usize = 40_000;

impl Pieces {
    fn of(faces: Vec<Piece>) -> Pieces {
        let none = (P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY));
        let span =
            |points: &[P2]| points.iter().fold(none, |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))));
        let boxes: Vec<(P2, P2)> = faces.iter().map(|(ring, _)| span(ring)).collect();
        let (lo, hi) = boxes.iter().fold(none, |(lo, hi), (a, b)| (P2(lo.0.min(a.0), lo.1.min(a.1)), P2(hi.0.max(b.0), hi.1.max(b.1))));
        let (east, north) = (hi.0 - lo.0 + 4.0 * TOL, hi.1 - lo.1 + 4.0 * TOL);
        if !(east.is_finite() && north.is_finite()) {
            return Pieces { faces, ..Pieces::default() };
        }
        // About a piece a cell, however long and thin the whole is.
        let count = faces.len().clamp(1, CELLS / 4) as f64;
        let side = (east * north / count).sqrt().max(east.max(north) / (CELLS / 4) as f64);
        let (wide, high) = ((east / side) as usize + 1, (north / side) as usize + 1);
        let mut kept = Pieces { faces, from: P2(lo.0 - 2.0 * TOL, lo.1 - 2.0 * TOL), side, wide, cells: vec![Vec::new(); wide * high] };
        for (n, (a, b)) in boxes.iter().enumerate() {
            let reach = P2(TOL, TOL);
            let ((x0, y0), (x1, y1)) = (kept.cell(*a - reach), kept.cell(*b + reach));
            for y in y0..=y1.min(high - 1) {
                for x in x0..=x1.min(wide - 1) {
                    if let Some(cell) = kept.cells.get_mut(y * wide + x) {
                        cell.push(n as u32);
                    }
                }
            }
        }
        kept
    }

    fn cell(&self, q: P2) -> (usize, usize) {
        // A float below zero, or none, is zero as a whole number.
        (((q.0 - self.from.0) / self.side) as usize, ((q.1 - self.from.1) / self.side) as usize)
    }

    /// The first piece over `q`, or within `TOL` of it.
    fn over(&self, q: P2) -> Option<&Piece> {
        let near = |r: &[P2]| geom::contains(r, q) || geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        if self.cells.is_empty() || q.0 < self.from.0 || q.1 < self.from.1 {
            return None;
        }
        let (x, y) = self.cell(q);
        let cell = (x < self.wide).then(|| self.cells.get(y * self.wide + x)).flatten()?;
        cell.iter().filter_map(|&n| self.faces.get(n as usize)).find(|(r, _)| near(r))
    }
}

/// A shaped top.
#[derive(Debug)]
pub struct Top {
    /// Its triangulation in plan.
    pub plan: Arc<Triangulation>,
    /// Each of the triangulation's corners where the top is.
    pub corners: Vec<[f64; 3]>,
    /// Each triangle's plane.
    pub planes: Vec<Plane>,
    merged: OnceLock<Vec<Slope>>,
    pieces: OnceLock<Pieces>,
}

impl Top {
    fn new(plan: Arc<Triangulation>, f: &Floor, top: Plane) -> Top {
        // West to east, so what lies at a corner is among the few beside it.
        let mut points: Vec<(P2, f64)> = f.shape.points.iter().map(|p| (p.at, p.z)).collect();
        points.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
        let height = |q: P2| {
            let from = points.partition_point(|(p, _)| p.0 < q.0 - TOL);
            let beside = points.iter().skip(from).take_while(|(p, _)| p.0 <= q.0 + TOL).filter(|(p, _)| p.dist(q) <= TOL);
            beside.min_by(|a, b| a.0.dist(q).total_cmp(&b.0.dist(q))).map_or(0.0, |(_, z)| *z)
        };
        let corners: Vec<[f64; 3]> = plan.points.iter().map(|&q| [q.0, q.1, top.at(q) + height(q)]).collect();
        let at = |i: usize| corners.get(i).copied().unwrap_or_default();
        let planes = plan.triangles.iter().map(|k| Plane::of(&k.map(at)).unwrap_or_else(|| Plane::flat(at(k[0])[2]))).collect();
        Top { plan, corners, planes, merged: OnceLock::new(), pieces: OnceLock::new() }
    }

    /// Its triangles made one where neighbours lie in one plane, within 0.01 mm ([`crate::model::Model::shape_planes`]).
    pub fn merged(&self) -> &[Slope] {
        self.merged.get_or_init(|| {
            let at = |i: usize| self.corners.get(i).copied().unwrap_or_default();
            triangulation::merge(&self.plan, &self.planes, &|plane: &Plane, i: usize| {
                (plane.at(P2(at(i)[0], at(i)[1])) - at(i)[2]).abs() <= 0.01
            })
        })
    }

    fn kept_pieces(&self) -> &Pieces {
        self.pieces.get_or_init(|| {
            Pieces::of(self.merged().iter().flat_map(|(loops, plane)| solid(loops, &[]).into_iter().map(move |r| (r, *plane))).collect())
        })
    }

    /// Its planes in convex pieces ([`crate::model::Model::floor_faces`]).
    pub fn pieces(&self) -> &[Piece] {
        &self.kept_pieces().faces
    }

    /// The plane of the piece over `q`, or within `TOL` of it.
    pub fn over(&self, q: P2) -> Option<Plane> {
        self.kept_pieces().over(q).map(|(_, plane)| *plane)
    }

    /// Its lowest and highest.
    pub fn range(&self) -> (f64, f64) {
        let used = self.plan.triangles.iter().flatten().filter_map(|&i| self.corners.get(i));
        used.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c[2]), hi.max(c[2])))
    }

    fn size(&self) -> usize {
        self.plan.points.len()
    }
}

/// All that something is made of, bit for bit.
type Key = Vec<u64>;

/// A triangulation, or why there is none.
type Plan = Result<Arc<Triangulation>, String>;

/// The most corners kept in all, about 40 MB of tops: past it the one asked for longest ago goes.
const CORNERS_KEPT: usize = 100_000;

/// Things kept by what they are made of, each with when it was last asked for and how many corners it holds.
#[derive(Debug)]
struct Store<T> {
    held: HashMap<Key, (u64, usize, T)>,
    corners: usize,
    asked: u64,
}

impl<T> Default for Store<T> {
    fn default() -> Store<T> {
        Store { held: HashMap::new(), corners: 0, asked: 0 }
    }
}

impl<T: Clone> Store<T> {
    fn get(&mut self, key: &Key) -> Option<T> {
        self.asked += 1;
        let (asked, _, made) = self.held.get_mut(key)?;
        *asked = self.asked;
        Some(made.clone())
    }

    fn keep(&mut self, key: Key, made: T, corners: usize) {
        self.asked += 1;
        if let Some((_, was, _)) = self.held.insert(key, (self.asked, corners, made)) {
            self.corners = self.corners.saturating_sub(was);
        }
        self.corners += corners;
        while self.corners > CORNERS_KEPT && self.held.len() > 1 {
            let Some(oldest) = self.held.iter().min_by_key(|(_, (asked, ..))| *asked).map(|(k, _)| k.clone()) else { return };
            if let Some((_, was, _)) = self.held.remove(&oldest) {
                self.corners = self.corners.saturating_sub(was);
            }
        }
    }
}

/// The tops a model and its copies keep.
#[derive(Debug, Default)]
pub struct Kept {
    plans: Mutex<Store<Plan>>,
    tops: Mutex<Store<Arc<Result<Top, String>>>>,
}

impl Kept {
    /// `f`'s top as it lies on `top`, open through `openings`; or why it doesn't triangulate.
    pub(crate) fn top(&self, f: &Floor, openings: &[Vec<P2>], top: Plane) -> Arc<Result<Top, String>> {
        let plan = plan_key(f, openings);
        let heights = [top.z, top.g.0, top.g.1].into_iter().chain(f.shape.points.iter().map(|p| p.z)).map(f64::to_bits);
        let key: Key = plan.iter().copied().chain(heights).collect();
        if let Some(kept) = self.tops.lock().ok().and_then(|mut kept| kept.get(&key)) {
            return kept;
        }
        let made = Arc::new(self.plan_by(plan, f, openings).map(|plan| Top::new(plan, f, top)));
        if let Ok(mut kept) = self.tops.lock() {
            let corners = made.as_ref().as_ref().map_or(1, Top::size);
            kept.keep(key, Arc::clone(&made), corners);
        }
        made
    }

    /// `f`'s top triangulated in plan, open through `openings`; or why it can't be.
    pub(crate) fn plan(&self, f: &Floor, openings: &[Vec<P2>]) -> Plan {
        self.plan_by(plan_key(f, openings), f, openings)
    }

    fn plan_by(&self, key: Key, f: &Floor, openings: &[Vec<P2>]) -> Plan {
        if let Some(kept) = self.plans.lock().ok().and_then(|mut kept| kept.get(&key)) {
            return kept;
        }
        let points: Vec<P2> = f.shape.points.iter().map(|p| p.at).collect();
        let lines: Vec<(P2, P2)> = f.shape.lines.iter().map(|l| (l.a, l.b)).collect();
        let made = triangulation::constrained(&f.boundary, openings, &points, &lines).map(Arc::new);
        if let Ok(mut kept) = self.plans.lock() {
            let corners = made.as_ref().map_or(1, |t| t.points.len());
            kept.keep(key, made.clone(), corners);
        }
        made
    }
}

/// What a top's triangulation in plan is made of: how many of each, then every one.
fn plan_key(f: &Floor, openings: &[Vec<P2>]) -> Key {
    let counts = [f.boundary.len(), openings.len(), f.shape.points.len(), f.shape.lines.len()];
    let counts = counts.into_iter().chain(openings.iter().map(Vec::len)).map(|n| n as u64);
    let lines = f.shape.lines.iter().flat_map(|l| [l.a, l.b]);
    let places = f.boundary.iter().chain(openings.iter().flatten()).copied().chain(f.shape.points.iter().map(|p| p.at)).chain(lines);
    counts.chain(places.flat_map(|p| [p.0.to_bits(), p.1.to_bits()])).collect()
}

mod preview;
