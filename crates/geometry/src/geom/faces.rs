//! The planar faces that segments enclose.

use super::*;
use serde::{Deserialize, Serialize};

/// The segments cut wherever another one crosses them or ends on them.
fn split(segs: &[(P2, P2)], tol: f64) -> Vec<(P2, P2)> {
    let grid = SegGrid::new(segs, tol);
    split_among(segs, tol, |i| grid.near(i))
}

/// [`split`] with each segment's others those `others` gives (in any order, each once: the cuts are sorted).
fn split_among(segs: &[(P2, P2)], tol: f64, others: impl Fn(usize) -> Vec<usize>) -> Vec<(P2, P2)> {
    let mut out = Vec::new();
    for (i, &(a, b)) in segs.iter().enumerate() {
        let mut ts = vec![0.0, 1.0];
        for j in others(i) {
            let Some(&(c, d)) = segs.get(j) else { continue };
            if i == j {
                continue;
            }
            // An end of the other segment on this one: a T-junction or a collinear overlap.
            for q in [c, d] {
                if dist_to_segment(q, a, b) <= tol {
                    ts.push(param_on_segment(q, a, b));
                }
            }
            ts.extend(crossing(a, b, c, d));
        }
        ts.sort_by(f64::total_cmp);
        let pts: Vec<P2> = ts.iter().map(|&t| a + (b - a) * t).collect();
        out.extend(pts.windows(2).filter_map(|w| match w {
            [p, q] if p.dist(*q) > tol => Some((*p, *q)),
            _ => None,
        }));
    }
    out
}

/// Segments' boxes, grown by a tolerance, in a grid of cells: a segment's others that may touch it are those that share
/// a cell with it. One whose box isn't in finite numbers, or spans too many cells, is with every other.
struct SegGrid {
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
    boxes: Vec<Option<[i64; 4]>>,
    wide: Vec<usize>,
    all: usize,
}

impl SegGrid {
    const MAX_CELLS: i64 = 1024;

    fn new(segs: &[(P2, P2)], tol: f64) -> SegGrid {
        // Cells about as big as a segment is long, on average, so each holds a few.
        let grow = tol.abs() + 1e-9;
        let finite: Vec<&(P2, P2)> = segs.iter().filter(|(a, b)| a.is_finite() && b.is_finite()).collect();
        let mean = finite.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / finite.len().max(1) as f64;
        let cell = (mean.max(grow * 4.0)).max(1e-6);
        let mut g = SegGrid { cells: Default::default(), boxes: Vec::with_capacity(segs.len()), wide: Vec::new(), all: segs.len() };
        for (k, (a, b)) in segs.iter().enumerate() {
            let c = [a.0.min(b.0) - grow, a.1.min(b.1) - grow, a.0.max(b.0) + grow, a.1.max(b.1) + grow].map(|v| (v / cell).floor());
            let ok = c.iter().all(|v| v.is_finite() && v.abs() < 1e15);
            let c = c.map(|v| v as i64);
            let b = (ok && (c[2] - c[0] + 1).saturating_mul(c[3] - c[1] + 1) <= Self::MAX_CELLS).then_some(c);
            match b {
                Some([x0, y0, x1, y1]) => {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            g.cells.entry((x, y)).or_default().push(k);
                        }
                    }
                }
                None => g.wide.push(k),
            }
            g.boxes.push(b);
        }
        g
    }

    /// Segment `i`'s others that may touch it.
    fn near(&self, i: usize) -> Vec<usize> {
        let Some(Some([x0, y0, x1, y1])) = self.boxes.get(i) else { return (0..self.all).collect() };
        let mut out = self.wide.clone();
        for x in *x0..=*x1 {
            for y in *y0..=*y1 {
                out.extend(self.cells.get(&(x, y)).into_iter().flatten());
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Every face of the planar graph the segments make, with ends closer than `tol` joined: each
/// bounded face counter-clockwise (positive area), and the outline of each connected piece
/// clockwise (negative area).
pub fn faces(segs: &[(P2, P2)], tol: f64) -> Vec<Vec<P2>> {
    faces_of(split(segs, tol), tol)
}

/// [`faces`], the segments cut by every other: its twin, which tests hold it to.
#[cfg(any(test, feature = "oracles"))]
pub fn faces_everywhere(segs: &[(P2, P2)], tol: f64) -> Vec<Vec<P2>> {
    faces_of(split_among(segs, tol, |_| (0..segs.len()).collect()), tol)
}

/// The faces of the graph of `split` segments, ends closer than `tol` one node: the first node within `tol` of an end, in
/// the order they were met, found among those of the grid cells round it.
fn faces_of(split: Vec<(P2, P2)>, tol: f64) -> Vec<Vec<P2>> {
    let mut nodes: Vec<P2> = Vec::new();
    let cell = if tol > 0.0 { tol } else { 0.0 };
    let key = |p: P2| ((p.0 / cell).floor() as i64, (p.1 / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    let mut node = |p: P2| {
        let found = if cell > 0.0 && p.is_finite() {
            let (x, y) = key(p);
            (x - 1..=x + 1)
                .flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)))
                .filter_map(|k| grid.get(&k))
                .flatten()
                .copied()
                .filter(|&i| nodes.get(i).is_some_and(|q| q.dist(p) <= tol))
                .min()
        } else {
            nodes.iter().position(|q| q.dist(p) <= tol)
        };
        match found {
            Some(i) => i,
            None => {
                nodes.push(p);
                if cell > 0.0 && p.is_finite() {
                    grid.entry(key(p)).or_default().push(nodes.len() - 1);
                }
                nodes.len() - 1
            }
        }
    };
    let mut edges = std::collections::BTreeSet::new();
    for (a, b) in split {
        let (i, j) = (node(a), node(b));
        if i != j {
            edges.insert((i.min(j), i.max(j)));
        }
    }
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for &(i, j) in &edges {
        around[i].push(j);
        around[j].push(i);
    }
    let angle = |from: usize, to: usize| {
        let d = nodes[to] - nodes[from];
        d.1.atan2(d.0)
    };
    for (i, list) in around.iter_mut().enumerate() {
        list.sort_by(|&a, &b| angle(i, a).total_cmp(&angle(i, b)));
    }
    // Walk each half-edge once, keeping the face on the left: at every node take the edge just
    // clockwise of the one we arrived along.
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for &(i, j) in &edges {
        for start in [(i, j), (j, i)] {
            let (mut u, mut v) = start;
            let mut face = Vec::new();
            while seen.insert((u, v)) {
                face.push(nodes[u]);
                let list = &around[v];
                let k = list.iter().position(|&w| w == u).unwrap_or(0);
                let w = list[(k + list.len() - 1) % list.len()];
                (u, v) = (v, w);
            }
            if !face.is_empty() {
                out.push(face);
            }
        }
    }
    out
}

/// A room-shaped region: an outer ring (counter-clockwise) and the islands standing inside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub outer: Vec<P2>,
    pub holes: Vec<Vec<P2>>,
}

impl Region {
    pub fn area(&self) -> f64 {
        area(&self.outer) - self.holes.iter().map(|h| area(h).abs()).sum::<f64>()
    }
    pub fn perimeter(&self) -> f64 {
        perimeter(&self.outer) + self.holes.iter().map(|h| perimeter(h)).sum::<f64>()
    }
}

/// The region around `p`: the smallest loop of segments enclosing it, minus any separate pieces
/// standing inside it (a shaft in an open office). `None` when nothing encloses `p`.
pub fn region_at(segs: &[(P2, P2)], p: P2, tol: f64) -> Option<Region> {
    region_in(&faces(segs, tol), p, tol)
}

/// The faces [`faces`] makes, each with its area and box found once: what [`region_in`] asks of every face, for each point,
/// asked of a plan once. A tower's storey placed thousands of room labels, each looking at every face.
#[derive(Debug, Clone, Default)]
pub struct Faces {
    rings: Vec<Vec<P2>>,
    areas: Vec<f64>,
    /// `[x0, y0, x1, y1]`, grown by [`Faces::SLACK`] so a point the ring holds is surely in it.
    boxes: Vec<[f64; 4]>,
}

impl Faces {
    /// How far past a ring's corners its box reaches, mm: past any rounding of [`contains`] at a ring's edge.
    const SLACK: f64 = 1.0;

    pub fn new(rings: Vec<Vec<P2>>) -> Faces {
        let areas = rings.iter().map(|f| area(f)).collect();
        let boxes = rings.iter().map(|f| ring_box(f, Faces::SLACK)).collect();
        Faces { rings, areas, boxes }
    }

    /// [`region_in`] among these faces: the same region, found by their boxes first.
    pub fn region_in(&self, p: P2, tol: f64) -> Option<Region> {
        let holds = |b: &[f64; 4], q: P2| b[0] <= q.0 && q.0 <= b[2] && b[1] <= q.1 && q.1 <= b[3];
        let all = || self.rings.iter().zip(&self.areas).zip(&self.boxes).map(|((f, a), b)| (f, *a, b));
        let (outer, _, ob) =
            all().filter(|(f, a, b)| *a > tol * tol && holds(b, p) && contains(f, p)).min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Outlines of other pieces lying inside it; ours is the one around `p`.
        let islands: Vec<&Vec<P2>> = all()
            .filter(|(f, a, b)| {
                *a < 0.0
                    && b[0] >= ob[0]
                    && b[1] >= ob[1]
                    && b[2] <= ob[2]
                    && b[3] <= ob[3]
                    && !contains(f, p)
                    && f.iter().all(|q| contains(outer, *q))
            })
            .map(|(f, _, _)| f)
            .collect();
        let holes = islands
            .iter()
            .filter(|h| !islands.iter().any(|o| !std::ptr::eq(*o, **h) && h.iter().all(|q| contains(o, *q))))
            .map(|h| h.iter().rev().copied().collect())
            .collect();
        let found = Region { outer: outer.clone(), holes };
        // Its twin, which tests hold it to: every face asked, as `region_in` asks.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(Some(&found), region_in(&self.rings, p, tol).as_ref(), "faces found by their boxes aren't those every face gives");
        }
        Some(found)
    }
}

/// What [`region_at`] answers, among faces already made by [`faces`]: the arrangement of a plan's walls is the costly part,
/// and a caller that asks about many points of one plan makes it once.
pub fn region_in(all: &[Vec<P2>], p: P2, tol: f64) -> Option<Region> {
    let outer = all.iter().filter(|f| area(f) > tol * tol && contains(f, p)).min_by(|a, b| area(a).total_cmp(&area(b)))?;
    // Outlines of other pieces lying inside it; ours is the one around `p`.
    let islands: Vec<&Vec<P2>> = all.iter().filter(|f| area(f) < 0.0 && !contains(f, p) && f.iter().all(|q| contains(outer, *q))).collect();
    let holes = islands
        .iter()
        .filter(|h| !islands.iter().any(|o| !std::ptr::eq(*o, **h) && h.iter().all(|q| contains(o, *q))))
        .map(|h| h.iter().rev().copied().collect())
        .collect();
    Some(Region { outer: outer.clone(), holes })
}
