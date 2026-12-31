//! BIMCraft measures along the wall segment. Joins and clipping also need positions
//! beyond its ends, so we add an unbounded station without changing the engine.

use crate::geom::P2;
pub use bimcraft_core::walls::sweep_through;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis(bimcraft_core::walls::Axis);

impl std::ops::Deref for Axis {
    type Target = bimcraft_core::walls::Axis;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Axis {
    pub fn new(start: P2, end: P2, arc: f64) -> Axis {
        Self(bimcraft_core::walls::Axis::new(start, end, arc))
    }

    /// The signed station on the continued axis, including points beyond either end.
    pub fn station(&self, p: P2) -> (f64, f64) {
        match self.arc() {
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
    fn stations_extend_past_both_ends_but_projection_stays_on_the_wall() {
        for sweep in [0., 90., -90., 240., -240.] {
            let axis = Axis::new(P2(200., 100.), P2(4200., 100.), sweep);
            let end = axis.length();
            for s in [-200., end / 3., end + 300.] {
                for off in [-75., 125.] {
                    let p = axis.at(s, off);
                    let (along, left) = axis.station(p);
                    assert!((along - s).abs() < 1e-8 && (left - off).abs() < 1e-8, "{sweep} at {s}");
                    let (on, left) = axis.project(p);
                    assert!((on - s.clamp(0., end)).abs() < 1e-8 && (left - off).abs() < 1e-8);
                }
            }
        }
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
