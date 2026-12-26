//! Where a curtain wall's parts stand: its grid's surface. A layout is worked out flat, `along` its run, `up` its face and
//! `across` from its grid plane (toward the exterior); the surface puts those in the model.
//!
//! - **Along.** A straight wall runs from its start to its end. A curved one is faceted: a straight chord from each vertical grid
//!   line to the next, its ends on the wall's arc, so every panel is flat and as wide as its segment (Revit's curved curtain wall
//!   with a vertical grid). Its run is the chords' length, which [`unrolled`] finds for the wall's sweep.
//! - **Up.** Upright, up is up. A slanted wall's face leans `slant` degrees toward its exterior, so its rows measure up the
//!   slope ([`Surface::height`]) and each part tilts with it.

use super::Direction;
use super::GridWay;
use super::SAME;
use super::Span;
use super::by_hand;
use super::divide;
use crate::geom::P2;
use crate::model::Model;
use crate::model::Wall;
use crate::walls::MAX_SLANT;
use std::f64::consts::PI;

/// A point in space, mm.
type P3 = [f64; 3];

/// A curtain wall's grid surface: its run in plan, its base, its grid plane and its lean.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// Where the run turns: how far along it, and the point on the wall's location line there. A straight wall's are its ends.
    pub knots: Vec<(f64, P2)>,
    base: f64,
    pub plane: f64,
    /// The sine and cosine of how far its face leans toward its exterior.
    lean: (f64, f64),
}

impl Surface {
    /// A straight wall's: from its start to its end.
    pub(crate) fn straight(m: &Model, w: &Wall, plane: f64) -> Surface {
        let len = w.start.dist(w.end);
        Surface { knots: vec![(0.0, w.start), (len, w.end)], base: m.own_base(w), plane, lean: lean(w) }
    }

    /// A curved wall's, its chords between the lines of `columns` (along a run `length` long), their ends on its arc.
    pub(crate) fn curved(m: &Model, w: &Wall, plane: f64, columns: &[Span], length: f64) -> Surface {
        let axis = w.axis();
        let (Some((c, r, a0, sweep)), true) = (axis.arc(), length > 0.0) else { return Surface::straight(m, w, plane) };
        let mut lines: Vec<f64> = columns.iter().map(|s| s.from).chain([length]).collect();
        lines.dedup_by(|a, b| (*a - *b).abs() < SAME);
        // Each chord turns as much as its length subtends; together scaled to the wall's sweep, so the last ends at its end.
        let turns: Vec<f64> = lines.windows(2).map(|p| chord_turn(p[1] - p[0], r)).collect();
        let total: f64 = turns.iter().sum();
        let scale = if total > 0.0 { sweep.abs() / total } else { 1.0 };
        let mut angle = 0.0;
        let mut knots = vec![(0.0, w.start)];
        for (i, turn) in turns.iter().enumerate() {
            angle += turn * scale;
            let a = a0 + sweep.signum() * angle;
            let at = if i + 1 == turns.len() { w.end } else { c + P2(a.cos(), a.sin()) * r };
            knots.push((lines[i + 1], at));
        }
        Surface { knots, base: m.own_base(w), plane, lean: lean(w) }
    }

    /// How long its run is.
    pub fn length(&self) -> f64 {
        self.knots.last().map_or(0.0, |k| k.0)
    }

    /// How tall its face is, up the slope, for a wall rising `rise` mm.
    pub fn height(&self, rise: f64) -> f64 {
        if self.lean.1 > 0.0 { rise / self.lean.1 } else { rise }
    }

    /// Whether it leans.
    pub fn leans(&self) -> bool {
        self.lean.0 != 0.0
    }

    /// Whether its run turns: a curved wall's.
    pub fn faceted(&self) -> bool {
        self.knots.len() > 2
    }

    /// The chord `along` lies on: its start, its end and how far along each is.
    pub fn chord(&self, along: f64) -> Option<((f64, P2), (f64, P2))> {
        let n = self.knots.len();
        if n < 2 {
            return None;
        }
        let i = self.knots.iter().position(|k| k.0 > along).unwrap_or(n - 1).clamp(1, n - 1);
        Some((self.knots[i - 1], self.knots[i]))
    }

    /// The way it runs at `along`, in plan: its chord's; at a line between two chords, halfway between theirs.
    pub fn way(&self, along: f64) -> P2 {
        let n = self.knots.len();
        if let Some(i) = (1..n.saturating_sub(1)).find(|i| (self.knots[*i].0 - along).abs() < SAME) {
            let (a, b) = ((self.knots[i].1 - self.knots[i - 1].1).unit(), (self.knots[i + 1].1 - self.knots[i].1).unit());
            let mid = a + b;
            if mid.length() > 1e-9 {
                return mid.unit();
            }
            return a;
        }
        self.chord(along).map_or(P2(1.0, 0.0), |(a, b)| (b.1 - a.1).unit())
    }

    /// The point `along` it, `off` mm toward its exterior (its left) from the location line, in plan, at its base.
    pub fn plan(&self, along: f64, off: f64) -> P2 {
        let Some(((a0, p0), (a1, p1))) = self.chord(along) else { return P2(0.0, 0.0) };
        let t = if a1 > a0 { (along - a0) / (a1 - a0) } else { 0.0 };
        let on = p0 + (p1 - p0) * t;
        on + self.way(along).perp() * off
    }

    /// The point of a part's frame `along` the run, `up` the face and `across` from the grid plane, in the model.
    pub fn at(&self, along: f64, up: f64, across: f64) -> P3 {
        let (sin, cos) = self.lean;
        let q = self.plan(along, self.plane + up * sin + across * cos);
        [q.0, q.1, self.base + up * cos - across * sin]
    }

    /// A part's axes at `along`: along the run, across the face toward the exterior, and up the face.
    pub fn axes(&self, along: f64, turn: f64) -> [P3; 3] {
        let (sin, cos) = self.lean;
        let u = self.way(along);
        let u = if turn == 0.0 { u } else { P2(u.0 * turn.cos() - u.1 * turn.sin(), u.0 * turn.sin() + u.1 * turn.cos()) };
        let n = u.perp();
        [[u.0, u.1, 0.0], [n.0 * cos, n.1 * cos, -sin], [n.0 * sin, n.1 * sin, cos]]
    }

    /// Where a point in plan is along it, and how far toward its exterior from the location line: on the nearest chord.
    pub fn project(&self, p: P2) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.0, 0.0);
        for k in self.knots.windows(2) {
            let ((a0, p0), (a1, p1)) = (k[0], k[1]);
            let d = p1 - p0;
            let len = d.length();
            if len <= 0.0 {
                continue;
            }
            let u = d * (1.0 / len);
            let t = (p - p0).dot(u).clamp(0.0, len);
            let off = (p - p0).dot(u.perp());
            let dist = p.dist(p0 + u * t);
            if dist < best.0 {
                best = (dist, a0 + (a1 - a0) * t / len, off);
            }
        }
        (best.1, best.2)
    }

    /// Where the line from `a` through `b` meets the grid's face: along the run and up the face.
    pub fn hit(&self, a: P3, b: P3) -> Option<(f64, f64)> {
        let (sin, cos) = self.lean;
        let mut best: Option<(f64, f64, f64)> = None;
        for k in self.knots.windows(2) {
            let ((a0, p0), (a1, p1)) = (k[0], k[1]);
            let len = p0.dist(p1);
            if len <= 0.0 {
                continue;
            }
            let u = (p1 - p0) * (1.0 / len);
            let n = u.perp();
            // The face's plane: through the chord at the grid plane, its normal across it.
            let o = p0 + n * self.plane;
            let normal = [n.0 * cos, n.1 * cos, -sin];
            let side = |p: P3| (p[0] - o.0) * normal[0] + (p[1] - o.1) * normal[1] + (p[2] - self.base) * normal[2];
            let (da, db) = (side(a), side(b));
            if (da - db).abs() < 1e-12 {
                continue;
            }
            let t = da / (da - db);
            let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
            let s = (P2(q[0], q[1]) - o).dot(u);
            let up = (q[2] - self.base) * cos + (P2(q[0], q[1]) - o).dot(n) * sin;
            let inside = (-SAME..=len + SAME).contains(&s);
            let along = a0 + (a1 - a0) * s / len;
            if (inside || self.knots.len() == 2) && best.is_none_or(|x| t.abs() < x.2.abs()) {
                best = Some((along, up, t));
            }
        }
        best.map(|(along, up, _)| (along, up))
    }
}

/// How far a wall leans, as a sine and cosine.
fn lean(w: &Wall) -> (f64, f64) {
    if w.slant == 0.0 || !w.slant.is_finite() {
        return (0.0, 1.0);
    }
    let a = w.slant.clamp(-MAX_SLANT, MAX_SLANT).to_radians();
    (a.sin(), a.cos())
}

/// How far a chord `length` long turns round a circle of radius `r`.
fn chord_turn(length: f64, r: f64) -> f64 {
    2.0 * (length / (2.0 * r)).clamp(-1.0, 1.0).asin()
}

/// How long a curved wall's run is: the length of chords between its vertical grid lines whose turns add up to its sweep. Found by
/// halving, as the lines a pattern lays depend on the length it's given. None for a straight wall.
pub(crate) fn unrolled(w: &Wall, columns: &Direction, count: usize) -> Option<f64> {
    let axis = w.axis();
    let (_, r, _, sweep) = axis.arc()?;
    let sweep = sweep.abs();
    if !(r.is_finite() && r > 0.0) {
        return None;
    }
    let turns = |length: f64| {
        let mut spans = divide(columns, length);
        if let Some(e) = w.curtain.as_ref().filter(|e| !e.grids.is_empty()) {
            by_hand(&mut spans, e, GridWay::Vertical, length, count);
        }
        let mut lines: Vec<f64> = spans.iter().map(|s| s.from).chain([length]).collect();
        lines.dedup_by(|a, b| (*a - *b).abs() < SAME);
        lines.windows(2).map(|p| chord_turn(p[1] - p[0], r)).sum::<f64>()
    };
    // Between the chord of the whole and the arc itself.
    let (mut lo, mut hi) = ((2.0 * r * (sweep / 2.0).min(PI / 2.0).sin()).max(SAME), r * sweep);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.0;
        if turns(mid) < sweep { lo = mid } else { hi = mid }
    }
    Some((lo + hi) / 2.0)
}
