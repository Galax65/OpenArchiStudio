//! The Magic Wand: an outline taken from what a plan shows. By an edge it is the outline that edge is part of, or the line it runs
//! in; away from every edge it is the smallest area that the edges round the point close, whatever elements they are of.

use std::collections::BTreeSet;

use crate::contour::{Contour, Kind};
use crate::curves::Curve;
use crate::geom::{self, Faces, P2};
use crate::ids::Id;
use crate::model::{Model, TOL};

/// The most lines one outline is followed through.
const MAX_LINES: usize = 2000;

/// An outline the wand found.
#[derive(Clone, Debug, PartialEq)]
pub struct Traced {
    /// Its lines and arcs, end to end.
    pub outline: Vec<Curve>,
    /// The walls standing free inside a closed area.
    pub holes: Vec<Vec<Curve>>,
    /// Whether the outline comes back to where it starts.
    pub closed: bool,
}

/// The edges of the elements a view shows, made once to ask about many points.
#[derive(Clone, Debug)]
pub struct Wand {
    contours: Vec<Contour>,
    /// What the edges of every element close, and what the walls alone do.
    areas: Option<Faces>,
    rooms: Faces,
}

fn segments(points: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    points.windows(2).filter_map(|w| Some((*w.first()?, *w.last()?)))
}

fn ring_curves(ring: &[P2]) -> Vec<Curve> {
    geom::ring_edges(&geom::corners(ring)).map(|(a, b)| Curve::line(a, b)).collect()
}

/// How far `p` is from the edges `c` shows.
fn distance(c: &Contour, p: P2) -> f64 {
    let rim = geom::ring_edges(&c.rim).map(|(a, b)| geom::dist_to_segment(p, a, b));
    c.lines.iter().map(|l| l.curve.dist(p)).chain(rim).fold(f64::INFINITY, f64::min)
}

/// The lines of `pool` that follow line `seed` end to end, both ways, as far as a loose end or a point where more than two
/// meet; and whether they come back round.
fn follow(pool: &[&Curve], seed: usize) -> (Vec<Curve>, bool) {
    let Some(first) = pool.get(seed) else { return (Vec::new(), false) };
    if first.is_closed() {
        return (vec![(*first).clone()], true);
    }
    let mut used = BTreeSet::from([seed]);
    let mut out = vec![(*first).clone()];
    for _ in 0..2 {
        while out.len() < MAX_LINES {
            let (Some(start), Some(end)) = (out.first().map(Curve::start), out.last().map(Curve::end)) else { break };
            if out.len() > 1 && start.dist(end) <= TOL {
                return (out, true);
            }
            let mut next = pool
                .iter()
                .enumerate()
                .filter(|(i, c)| !used.contains(i) && !c.is_closed() && (c.start().dist(end) <= TOL || c.end().dist(end) <= TOL));
            let (Some((i, c)), None) = (next.next(), next.next()) else { break };
            used.insert(i);
            out.push(if c.start().dist(end) <= TOL { (*c).clone() } else { c.reversed() });
        }
        // And from its other end; the second time round this puts the lines back the way the seed runs.
        out = out.iter().rev().map(Curve::reversed).collect();
    }
    (out, false)
}

impl Wand {
    /// The wand over the elements of `shown` that have an outline or a line: walls, slabs, roofs, fills, detail lines and the rest
    /// a contour is edited of.
    pub fn new(m: &Model, shown: &BTreeSet<Id>) -> Wand {
        let contours: Vec<Contour> = shown.iter().filter_map(|id| Contour::of(m, *id)).collect();
        let walls: Vec<(P2, P2)> = contours.iter().filter(|c| c.kind == Kind::Wall).flat_map(|c| geom::ring_edges(&c.rim)).collect();
        // A pipe's or a beam's axis closes nothing.
        let drawn = contours.iter().filter(|c| !matches!(c.kind, Kind::Wall | Kind::Axis)).flat_map(|c| &c.lines);
        let mut edges: Vec<(P2, P2)> = drawn.flat_map(|l| segments(&l.curve.points()).collect::<Vec<_>>()).collect();
        let rooms = Faces::new(geom::faces(&walls, TOL));
        // A plan containing only walls has just one set of faces.
        let areas = (!edges.is_empty()).then(|| {
            edges.extend(walls);
            Faces::new(geom::faces(&edges, TOL))
        });
        Wand { areas, rooms, contours }
    }

    /// The outline at `p`: of the edge within `reach` of it, else the area round it. None where there is neither.
    pub fn at(&self, p: P2, reach: f64) -> Option<Traced> {
        if !p.is_finite() {
            return None;
        }
        // Of two edges in one place the one with an outline of its own goes before a wall's.
        let near = self.contours.iter().map(|c| (distance(c, p), c)).filter(|(d, _)| *d <= reach).min_by(|(a, x), (b, y)| {
            let wall = |c: &Contour| c.kind == Kind::Wall;
            if (a - b).abs() <= TOL { wall(x).cmp(&wall(y)) } else { a.total_cmp(b) }
        });
        match near {
            Some((_, c)) => self.edge(c, p),
            None => self.area(p),
        }
    }

    fn edge(&self, c: &Contour, p: P2) -> Option<Traced> {
        let own: Vec<&Curve> = c.lines.iter().map(|l| &l.curve).collect();
        let (nearest, _) = own.iter().enumerate().min_by(|(_, a), (_, b)| a.dist(p).total_cmp(&b.dist(p)))?;
        // Walls and detail lines are elements of one line each: theirs runs on through the others.
        let (outline, closed) = if matches!(c.kind, Kind::Wall | Kind::Line) {
            let others = self.contours.iter().filter(|o| o.kind == c.kind && !std::ptr::eq(*o, c));
            let pool: Vec<&Curve> = own.iter().copied().chain(others.flat_map(|o| o.lines.iter().map(|l| &l.curve))).collect();
            follow(&pool, nearest)
        } else {
            follow(&own, nearest)
        };
        Some(Traced { outline, holes: Vec::new(), closed })
    }

    fn area(&self, p: P2) -> Option<Traced> {
        let found = self.areas.as_ref().unwrap_or(&self.rooms).region_in(p, TOL)?;
        // Only walls leave a hole: a line or a fill drawn on a floor doesn't cut it.
        let holes = if self.areas.is_some() { self.rooms.region_in(p, TOL).map(|r| r.holes).unwrap_or_default() } else { found.holes };
        let inside = |h: &&Vec<P2>| h.iter().all(|q| geom::contains(&found.outer, *q));
        let holes = holes.iter().filter(inside).map(|h| ring_curves(h)).collect();
        Some(Traced { outline: ring_curves(&found.outer), holes, closed: true })
    }
}
