//! The box that selects.

use super::*;

/// A selection box dragged from one point to another (a screen's pixels or a plan's millimetres alike): dragged
/// left to right it is a window, which takes what lies wholly inside it; right to left a crossing, which takes what lies inside
/// it or crosses its edges too. The one rule every view that boxes elements goes by (an adaptive object's modelling view, a
/// object's plans and elevations), each handing it what it draws an element with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectBox {
    pub lo: P2,
    pub hi: P2,
    pub crossing: bool,
}

impl SelectBox {
    /// The box dragged from `from` to `to`: a crossing when dragged leftwards, else a window.
    pub fn dragged(from: P2, to: P2) -> SelectBox {
        SelectBox { lo: P2(from.0.min(to.0), from.1.min(to.1)), hi: P2(from.0.max(to.0), from.1.max(to.1)), crossing: to.0 < from.0 }
    }

    /// Whether `p` lies in it, its edges counting.
    pub fn holds(&self, p: P2) -> bool {
        p.0 >= self.lo.0 && p.0 <= self.hi.0 && p.1 >= self.lo.1 && p.1 <= self.hi.1
    }

    /// Whether some of segment `a`-`b` lies in it: clipped to it, something is left (Liang-Barsky).
    pub fn meets(&self, a: P2, b: P2) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for (den, num) in [(-dx, a.0 - self.lo.0), (dx, self.hi.0 - a.0), (-dy, a.1 - self.lo.1), (dy, self.hi.1 - a.1)] {
            if den.abs() < 1e-12 {
                if num < 0. {
                    return false;
                }
            } else {
                let t = num / den;
                if den < 0. { lo = lo.max(t) } else { hi = hi.min(t) }
            }
        }
        lo <= hi
    }

    /// Whether it takes an element drawn as `pieces`, segments (a point is one of no length): a window when every one of them
    /// lies in it, a crossing when any lies in it or crosses its edges. What draws nothing, or anything not finite, is never
    /// taken.
    pub fn takes(&self, pieces: &[(P2, P2)]) -> bool {
        if pieces.is_empty() || pieces.iter().any(|(a, b)| !a.is_finite() || !b.is_finite()) {
            return false;
        }
        if self.crossing {
            pieces.iter().any(|(a, b)| self.holds(*a) || self.holds(*b) || self.meets(*a, *b))
        } else {
            pieces.iter().all(|(a, b)| self.holds(*a) && self.holds(*b))
        }
    }

    /// Whether some of triangle `t` lies in it, its edges counting: a corner of the triangle in it, an edge of the triangle
    /// across it, or the whole of it inside the triangle. What a crossing takes a face by, where a face selects what it is
    /// of (Select Elements by Face). A triangle not finite is never touched.
    pub fn touches(&self, t: &[P2; 3]) -> bool {
        if t.iter().any(|p| !p.is_finite()) {
            return false;
        }
        if t.iter().any(|p| self.holds(*p)) || (0..3).any(|k| self.meets(t[k], t[(k + 1) % 3])) {
            return true;
        }
        // None of its edges reaches the box: the box is wholly inside it or wholly outside, as any one of its corners is.
        let side = |a: P2, b: P2, p: P2| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        let s = [side(t[0], t[1], self.lo), side(t[1], t[2], self.lo), side(t[2], t[0], self.lo)];
        side(t[0], t[1], t[2]).abs() > 1e-12 && (s.iter().all(|x| *x >= 0.0) || s.iter().all(|x| *x <= 0.0))
    }
}
