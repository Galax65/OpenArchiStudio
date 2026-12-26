//! What `walls` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
use std::f64::consts::PI;
use std::f64::consts::TAU;

/// A wall's location line, from its start to its end: straight, or an arc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub start: P2,
    pub end: P2,
    /// An arc's centre, its radius, the angle its start lies at from the centre, and how far it
    /// sweeps from there (radians, counter-clockwise positive).
    arc: Option<(P2, f64, f64, f64)>,
}

impl Axis {
    /// From `start` to `end`, turning `arc` degrees.
    pub fn new(start: P2, end: P2, arc: f64) -> Axis {
        let (sweep, d) = (arc.to_radians(), start.dist(end));
        if !(sweep.is_finite() && sweep.abs() > 1e-9 && d > 0.0) {
            return Axis { start, end, arc: None };
        }
        let half = sweep.abs() / 2.0;
        // The centre: off the chord's middle, to its left turning left, past half a circle to its right.
        let c = (start + end) * 0.5 + (end - start).unit().perp() * (sweep.signum() * d / (2.0 * half.tan()));
        Axis { start, end, arc: Some((c, d / (2.0 * half.sin()), (start.1 - c.1).atan2(start.0 - c.0), sweep)) }
    }

    pub fn centre(&self) -> Option<P2> {
        self.arc.map(|a| a.0)
    }

    pub fn radius(&self) -> Option<f64> {
        self.arc.map(|a| a.1)
    }

    /// The box round it that holds its body: an arc may bulge past its ends, so the box round its circle, else its ends.
    /// What a cheap "is anything near the cursor" asks before a wall's heights or an opening's type are worked out.
    pub fn extent(&self) -> [P2; 2] {
        match (self.centre(), self.radius()) {
            (Some(c), Some(r)) => [c + P2(-r, -r), c + P2(r, r)],
            _ => [self.start, self.end],
        }
    }

    /// An arc's centre, radius, the angle its start lies at from the centre and how far it sweeps (radians,
    /// counter-clockwise positive); none when it's straight.
    pub fn arc(&self) -> Option<(P2, f64, f64, f64)> {
        self.arc
    }

    pub fn length(&self) -> f64 {
        match self.arc {
            Some((_, r, _, sweep)) => r * sweep.abs(),
            None => self.start.dist(self.end),
        }
    }

    /// The angle from the centre `s` mm along an arc.
    fn angle(r: f64, a0: f64, sweep: f64, s: f64) -> f64 {
        a0 + sweep.signum() * s / r
    }

    /// The way it runs `s` mm along it.
    pub fn tangent(&self, s: f64) -> P2 {
        match self.arc {
            Some((_, r, a0, sweep)) => {
                let a = Axis::angle(r, a0, sweep, s);
                P2(-a.sin(), a.cos()) * sweep.signum()
            }
            None => (self.end - self.start).unit(),
        }
    }

    /// The point `s` mm along it, `off` mm to its left.
    pub fn at(&self, s: f64, off: f64) -> P2 {
        match self.arc {
            // Turning left, its left is toward the centre.
            Some((c, r, a0, sweep)) => {
                let a = Axis::angle(r, a0, sweep, s);
                c + P2(a.cos(), a.sin()) * (r - sweep.signum() * off)
            }
            None => {
                let u = (self.end - self.start).unit();
                self.start + u * s + u.perp() * off
            }
        }
    }

    /// How far along it the point nearest `p` is (from 0 to its length), and how far to its left
    /// `p` lies.
    pub fn project(&self, p: P2) -> (f64, f64) {
        let (s, d) = self.station(p);
        (s.clamp(0., self.length()), d)
    }

    /// The signed station on the continued axis, including points beyond either end.
    pub fn station(&self, p: P2) -> (f64, f64) {
        match self.arc {
            Some((c, r, a0, sweep)) => {
                // Turned from its start the way it turns, counted from its middle so a point past
                // either end goes to the nearer one.
                let mid = sweep.abs() / 2.0;
                let t = (sweep.signum() * ((p.1 - c.1).atan2(p.0 - c.0) - a0) - mid + PI).rem_euclid(TAU) - PI + mid;
                (t * r, sweep.signum() * (r - p.dist(c)))
            }
            None => {
                let u = (self.end - self.start).unit();
                ((p - self.start).dot(u), (p - self.start).dot(u.perp()))
            }
        }
    }

    /// How far `p` is from the line `off` mm to its left.
    pub fn distance(&self, p: P2, off: f64) -> f64 {
        p.dist(self.at(self.project(p).0, off))
    }

    /// Where it's cut into pieces from `s0` to `s1`: the two, and along an arc, enough between that
    /// no chord strays a millimetre from it or turns more than 5°.
    pub fn stations(&self, s0: f64, s1: f64) -> Vec<f64> {
        let n = match self.arc {
            Some((_, r, _, _)) => {
                let step = (2.0 * (1.0 - 1.0 / r.max(2.0)).acos()).min(5f64.to_radians());
                ((s1 - s0).abs() / r / step).ceil().clamp(1.0, 720.0) as usize
            }
            None => 1,
        };
        (0..=n).map(|i| s0 + (s1 - s0) * i as f64 / n as f64).collect()
    }

    /// Points from `s0` to `s1` along the line `off` mm to its left: see [`Axis::stations`].
    pub fn points(&self, s0: f64, s1: f64, off: f64) -> Vec<P2> {
        self.stations(s0, s1).into_iter().map(|s| self.at(s, off)).collect()
    }
}

/// How far an arc from `a` through `p` to `b` turns, degrees counter-clockwise: 0 when `p` lies on
/// the line from `a` to `b`, more the farther it bows out to the right.
pub fn sweep_through(a: P2, p: P2, b: P2) -> f64 {
    let (u, v) = (a - p, b - p);
    let side = (b - a).cross(p - a);
    if side.abs() <= 1e-9 * (b - a).length() * (p - a).length() {
        return 0.0;
    }
    // Twice the angle the chord subtends beyond the one at `p`, the way the arc turns.
    let sweep = 2.0 * (PI - u.cross(v).atan2(u.dot(v)).abs());
    if side < 0.0 { sweep.to_degrees() } else { -sweep.to_degrees() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: P2, b: P2) -> bool {
        a.dist(b) < 1e-6
    }

    #[test]
    fn an_arc_through_three_points_turns_toward_the_middle_one() {
        assert!((sweep_through(P2(0.0, 0.0), P2(2000.0, -2000.0), P2(4000.0, 0.0)) - 180.0).abs() < 1e-9);
        assert!((sweep_through(P2(0.0, 0.0), P2(2000.0, 2000.0), P2(4000.0, 0.0)) + 180.0).abs() < 1e-9);
        let a = Axis::new(P2(100.0, 50.0), P2(2100.0, -900.0), -75.0);
        assert!((sweep_through(a.start, a.at(700.0, 0.0), a.end) + 75.0).abs() < 1e-9);
        assert_eq!(sweep_through(P2(0.0, 0.0), P2(1000.0, 0.0), P2(4000.0, 0.0)), 0.0);
    }

    #[test]
    fn arcs_turn_left_for_a_positive_sweep_and_measure_along_themselves() {
        // From west to east turning left a half circle: it bulges south.
        let a = Axis::new(P2(0.0, 0.0), P2(4000.0, 0.0), 180.0);
        assert!(near(a.centre().unwrap(), P2(2000.0, 0.0)) && (a.radius().unwrap() - 2000.0).abs() < 1e-9);
        assert!(near(a.at(a.length() / 2.0, 0.0), P2(2000.0, -2000.0)));
        assert!(near(a.tangent(0.0), P2(0.0, -1.0)), "it sets off south");
        // Its left is toward the centre; a point projects to how far along it lies and how far left.
        assert!(near(a.at(a.length() / 2.0, 100.0), P2(2000.0, -1900.0)));
        let (s, left) = a.project(P2(2000.0, -2100.0));
        assert!((s - a.length() / 2.0).abs() < 1e-6 && (left + 100.0).abs() < 1e-9);
        assert_eq!(a.project(P2(-500.0, 300.0)).0, 0.0, "past its start, its start");
        // Past half a circle its centre is to the right of the chord.
        let big = Axis::new(P2(0.0, 0.0), P2(2000.0, 0.0), 270.0);
        assert!(big.centre().unwrap().1 < 0.0);
        assert!((big.length() - 1.5 * PI * big.radius().unwrap()).abs() < 1e-6);
        let points = a.points(0.0, a.length(), 0.0);
        assert!(points.len() > 30 && points.iter().all(|p| (p.dist(P2(2000.0, 0.0)) - 2000.0).abs() < 1e-6));
    }
}
