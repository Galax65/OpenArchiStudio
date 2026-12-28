//! What Shape Editing's tools pick and snap to on a shaped top (a floor's, a flat roof's, a toposolid's), in a plan and in the
//! 3D view: worked out once for a state of the model ([`ShapePicks`]) and asked at every move of the cursor, which only
//! measures how far each is. After BIMCraft's `ShapePicks` (25541067f042, PR #1226).

use std::collections::HashMap;

use super::{Camera, P3};
use crate::geom::{self, P2};
use crate::model::{Floor, Model, TOL};

/// An edge of a shape by its two ends: in plan, and in the model where its top is.
pub type ShapeEdge = ((P2, P2), [P3; 2]);

/// Where a shape snap lands in plan, the edge it's on (in plan, or in the model) to light up, and which it was.
pub type PlanSnap = (P2, Option<(P2, P2)>, ShapeSnap);

pub type ModelSnap = (P2, Option<[P3; 2]>, ShapeSnap);

/// What a shape snap found, by priority: a point or corner, an edge's middle, or the nearest point along an edge. (Its
/// edges meet only at its points, being one triangulation's, so an intersection is always an endpoint.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeSnap {
    Endpoint,
    Midpoint,
    Nearest,
}

/// What can be picked of a floor's shape and snapped to.
#[derive(Clone, Debug, Default)]
pub struct ShapePicks {
    /// Its shape's points and its outline's and openings' corners, in plan and where its top is there.
    pub handles: Vec<(P2, P3)>,
    /// Its split lines, and the edges of its outline and openings.
    pub edges: Vec<ShapeEdge>,
    /// The creases between its planes (`Model::shape_creases`), its outline's and openings' edges among them.
    pub creases: Vec<[P3; 2]>,
    /// Those of the creases that are its folding lines (`Model::shape_folds`).
    pub folds: Vec<ShapeEdge>,
}

impl ShapePicks {
    pub fn of(m: &Model, f: &Floor) -> ShapePicks {
        let top = m.shape_tops(f);
        let lift = |q: P2| [q.0, q.1, top(q)];
        let rings = || std::iter::once(&f.boundary).chain(&f.openings);
        // Each place once, the first of those within `TOL` of each other: looked for in the squares beside its own.
        let mut handles: Vec<(P2, P3)> = Vec::new();
        let mut there: HashMap<(i64, i64), Vec<P2>> = HashMap::new();
        for q in f.shape.points.iter().map(|p| p.at).chain(rings().flatten().copied()) {
            let (x, y) = ((q.0 / TOL).floor() as i64, (q.1 / TOL).floor() as i64);
            let beside = (x - 1..=x + 1).flat_map(|i| (y - 1..=y + 1).map(move |j| (i, j)));
            if !beside.filter_map(|c| there.get(&c)).flatten().any(|h| h.dist(q) <= TOL) {
                there.entry((x, y)).or_default().push(q);
                handles.push((q, lift(q)));
            }
        }
        let edges = f.shape.lines.iter().map(|l| (l.a, l.b)).chain(rings().flat_map(|r| geom::ring_edges(r)));
        let edges = edges.map(|(a, b)| ((a, b), [lift(a), lift(b)])).collect();
        let creases = m.shape_creases(f);
        let folds = m.folds_among(f, &creases).map(|[a, b]| ((P2(a[0], a[1]), P2(b[0], b[1])), [a, b])).collect();
        ShapePicks { handles, edges, creases, folds }
    }

    /// What a click at plan point `q` picks in a plan, within `reach` mm: the nearest point or corner; else both ends of the
    /// nearest edge, its folding lines among them; else nothing.
    pub fn in_plan(&self, q: P2, reach: f64) -> Vec<P2> {
        self.nearest(reach, |at, _| Some(at.dist(q)), |(a, b), _| Some(geom::dist_to_segment(q, a, b)))
    }

    /// What a click at pixel `at` picks in the 3D view through `cam`, as [`in_plan`](Self::in_plan) does in a plan, within
    /// `reach` pixels.
    pub fn in_3d(&self, cam: &Camera, at: (f64, f64), reach: f64) -> Vec<P2> {
        let q = P2(at.0, at.1);
        self.nearest(reach, |_, p| Some(shown(cam, p)?.dist(q)), |_, [a, b]| Some(geom::dist_to_segment(q, shown(cam, a)?, shown(cam, b)?)))
    }

    fn nearest(&self, reach: f64, to_point: impl Fn(P2, P3) -> Option<f64>, to_edge: impl Fn((P2, P2), [P3; 2]) -> Option<f64>) -> Vec<P2> {
        let near = self.handles.iter().filter_map(|&(q, p)| Some((q, to_point(q, p)?))).filter(|(_, d)| *d <= reach);
        if let Some((q, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) {
            return vec![q];
        }
        let edges = self.edges.iter().chain(&self.folds);
        let near = edges.filter_map(|&(e, at)| Some((e, to_edge(e, at)?))).filter(|(_, d)| *d <= reach);
        near.min_by(|x, y| x.1.total_cmp(&y.1)).map_or_else(Vec::new, |((a, b), _)| vec![a, b])
    }

    /// Where Add Point or Add Split Line snaps near plan point `q` in a plan, within `reach` mm: the nearest point or corner;
    /// else the middle of an edge (its outline's, an opening's, a split line, or a crease between its planes); else the
    /// nearest point on the nearest edge; with the edge to light up, and which it was. None away from them all.
    pub fn snap_in_plan(&self, q: P2, reach: f64) -> Option<PlanSnap> {
        let near = self.handles.iter().map(|(c, _)| (*c, c.dist(q))).filter(|(_, d)| *d <= reach);
        if let Some((c, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) {
            return Some((c, None, ShapeSnap::Endpoint));
        }
        let creases = self.creases.iter().map(|[a, b]| (P2(a[0], a[1]), P2(b[0], b[1])));
        let edges = || self.edges.iter().map(|(e, _)| *e).chain(creases.clone());
        let mid = |(a, b): (P2, P2)| (a + b) * 0.5;
        let near = edges().map(|e| (e, mid(e).dist(q))).filter(|(_, d)| *d <= reach);
        if let Some((e, _)) = near.min_by(|x, y| x.1.total_cmp(&y.1)) {
            return Some((mid(e), Some(e), ShapeSnap::Midpoint));
        }
        let near = edges().map(|(a, b)| ((a, b), geom::dist_to_segment(q, a, b))).filter(|(_, d)| *d <= reach);
        let ((a, b), _) = near.min_by(|x, y| x.1.total_cmp(&y.1))?;
        let t = geom::param_on_segment(q, a, b).clamp(0.0, 1.0);
        Some((a + (b - a) * t, Some((a, b)), ShapeSnap::Nearest))
    }

    /// Where Add Point or Add Split Line snaps near pixel `at` in the 3D view through `cam`, within `reach` pixels, as in a
    /// plan ([`snap_in_plan`](Self::snap_in_plan)): the nearest point or corner; else an edge's middle; else the point under
    /// the cursor on the nearest edge; with that edge in the model to light up, and which it was. None away from them all.
    pub fn snap_in_3d(&self, cam: &Camera, at: (f64, f64), reach: f64) -> Option<ModelSnap> {
        let q = P2(at.0, at.1);
        let near = self.handles.iter().filter_map(|(c, p)| Some((*c, shown(cam, *p)?.dist(q)))).filter(|(_, d)| *d <= reach);
        if let Some((c, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) {
            return Some((c, None, ShapeSnap::Endpoint));
        }
        // The creases first (its outline's and openings' edges among them), then its split lines, where its top is.
        let lines = || self.creases.iter().copied().chain(self.edges.iter().map(|(_, e)| *e));
        let lerp = |[a, b]: [P3; 2], t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        let off = |e: [P3; 2], t: f64| shown(cam, lerp(e, t)).map_or(f64::INFINITY, |s| s.dist(q));
        let near = lines().map(|e| (e, off(e, 0.5))).filter(|(_, d)| *d <= reach);
        if let Some((e, _)) = near.min_by(|x, y| x.1.total_cmp(&y.1)) {
            let p = lerp(e, 0.5);
            return Some((P2(p[0], p[1]), Some(e), ShapeSnap::Midpoint));
        }
        // Along an edge, how far its picture lies from the cursor falls then rises, even in perspective: narrowed down to it.
        let nearest = |e: [P3; 2]| {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..60 {
                let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
                if off(e, a) < off(e, b) { hi = b } else { lo = a }
            }
            let t = (lo + hi) / 2.0;
            (t, off(e, t))
        };
        // Only an edge whose picture passes within reach: a survey has thousands, each narrowed down in 120 steps. One partly
        // behind the eye has no straight picture, and is narrowed down as it is.
        let passes = |e: &[P3; 2]| match (shown(cam, e[0]), shown(cam, e[1])) {
            (Some(a), Some(b)) => geom::dist_to_segment(q, a, b) <= reach + 1.0,
            _ => true,
        };
        let near = lines().filter(passes).map(|e| (e, nearest(e))).filter(|(_, (_, d))| *d <= reach);
        let (e, (t, _)) = near.min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
        let p = lerp(e, t);
        Some((P2(p[0], p[1]), Some(e), ShapeSnap::Nearest))
    }
}

/// Where the picture through `cam` shows `p`, in pixels.
fn shown(cam: &Camera, p: P3) -> Option<P2> {
    let (x, y, z) = cam.project(p);
    (x.is_finite() && y.is_finite() && z.is_finite()).then_some(P2(x, y))
}

/// Where pixel `at` meets floor `f`'s top in the 3D view through `cam`, in plan: on the nearest of its planes there.
pub fn on_floor_top(m: &Model, f: &Floor, cam: &Camera, at: (f64, f64)) -> Option<P2> {
    let kept = (!f.shape.is_empty()).then(|| m.shaped_top(f));
    let made;
    let faces = match kept.as_deref() {
        Some(Ok(top)) => top.pieces(),
        _ => {
            made = m.floor_faces(f);
            &made
        }
    };
    let mut best: Option<(f64, P2)> = None;
    for (ring, plane) in faces {
        let Some(p) = cam.on_slope(at, *plane) else { continue };
        let q = P2(p[0], p[1]);
        let inside = geom::contains(ring, q) || geom::ring_edges(ring).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        let near = cam.project(p).2;
        if inside && near.is_finite() && best.is_none_or(|(n, _)| near > n) {
            best = Some((near, q));
        }
    }
    best.map(|(_, q)| q)
}
