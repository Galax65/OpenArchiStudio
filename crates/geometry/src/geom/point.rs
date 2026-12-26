//! A plan point, and the edges of a rectangle.

use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul, Sub};

/// A plan point or vector in millimetres (x east, y north), written as `[x, y]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct P2(pub f64, pub f64);

impl Add for P2 {
    type Output = P2;
    fn add(self, o: P2) -> P2 {
        P2(self.0 + o.0, self.1 + o.1)
    }
}

impl Sub for P2 {
    type Output = P2;
    fn sub(self, o: P2) -> P2 {
        P2(self.0 - o.0, self.1 - o.1)
    }
}

impl Mul<f64> for P2 {
    type Output = P2;
    fn mul(self, k: f64) -> P2 {
        P2(self.0 * k, self.1 * k)
    }
}

impl P2 {
    pub fn dot(self, o: P2) -> f64 {
        self.0 * o.0 + self.1 * o.1
    }
    pub fn cross(self, o: P2) -> f64 {
        self.0 * o.1 - self.1 * o.0
    }
    pub fn length(self) -> f64 {
        self.0.hypot(self.1)
    }
    pub fn dist(self, o: P2) -> f64 {
        (self - o).length()
    }
    /// The unit vector along `self` (zero stays zero).
    pub fn unit(self) -> P2 {
        let l = self.length();
        if l > 0.0 { self * (1.0 / l) } else { P2(0.0, 0.0) }
    }
    /// Turned 90° counter-clockwise.
    pub fn perp(self) -> P2 {
        P2(-self.1, self.0)
    }
    pub fn is_finite(self) -> bool {
        self.0.is_finite() && self.1.is_finite()
    }
}

/// Where a rectangle's edges have their grips, at their middles: west, east, south and north (a
/// crop region's in a section: its start, its end, its bottom and its top).
pub fn edge_grips([lo, hi]: [P2; 2]) -> [P2; 4] {
    let mid = (lo + hi) * 0.5;
    [P2(lo.0, mid.1), P2(hi.0, mid.1), P2(mid.0, lo.1), P2(mid.0, hi.1)]
}

/// The rectangle with edge `k` (as [`edge_grips`] orders them) moved to `p`, at least 100 mm across.
pub fn move_edge([lo, hi]: [P2; 2], k: usize, p: P2) -> [P2; 2] {
    match k {
        0 => [P2(p.0.min(hi.0 - 100.0), lo.1), hi],
        1 => [lo, P2(p.0.max(lo.0 + 100.0), hi.1)],
        2 => [P2(lo.0, p.1.min(hi.1 - 100.0)), hi],
        _ => [lo, P2(hi.0, p.1.max(lo.1 + 100.0))],
    }
}
