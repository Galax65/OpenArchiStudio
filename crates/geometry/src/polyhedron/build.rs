//! Bodies made from what is drawn: a flat face, one raised, a box, a profile turned about an axis.

use super::Edge;
use super::EdgeKind;
use super::Face;
use super::NEAR;
use super::Polyhedron;
use super::either;
use crate::geom;
use crate::geom::P2;
use crate::view3d::P3;

/// The most panels of a whole turn.
pub const MAX_SEGMENTS: u32 = 360;

impl Polyhedron {
    /// A flat face at `z`, looking up: `ring` either way round, less `holes`. A skin.
    pub fn polygon(ring: &[P2], holes: &[Vec<P2>], z: f64) -> Polyhedron {
        let mut out = Polyhedron::default();
        let mut lay = |ring: &[P2], up: bool| -> Vec<u32> {
            let first = out.points.len() as u32;
            out.points.extend(ring.iter().map(|p| [p.0, p.1, z]));
            let places = first..first + ring.len() as u32;
            if (geom::area(ring) > 0.) == up { places.collect() } else { places.rev().collect() }
        };
        let face = Face { ring: lay(ring, true), holes: holes.iter().map(|h| lay(h, false)).collect(), finish: None };
        out.faces.push(face);
        out.tidy();
        out
    }

    /// `ring` less `holes` raised from `low` to `high`, whichever is over the other.
    pub fn prism(ring: &[P2], holes: &[Vec<P2>], low: f64, high: f64) -> Result<Polyhedron, String> {
        let mut out = Polyhedron::polygon(ring, holes, low.min(high));
        out.push(0, (high - low).abs())?;
        Ok(out)
    }

    /// A box between two corners.
    pub fn block(a: P3, b: P3) -> Result<Polyhedron, String> {
        let (lo, hi): (P3, P3) = (std::array::from_fn(|k| a[k].min(b[k])), std::array::from_fn(|k| a[k].max(b[k])));
        if (0..3).any(|k| hi[k] - lo[k] < NEAR) {
            return Err("a box has a length, a width and a height".into());
        }
        Polyhedron::prism(&[P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])], &[], lo[2], hi[2])
    }

    /// `profile` turned about the upright axis through the origin: x is how far a corner is from the axis, y how high. It is
    /// open, or a ring where `closed`; what it goes round is filled where its ends lie on the axis, or it is a ring. `turn` is
    /// in degrees, counter-clockwise from x, and `segments` the panels of a whole turn.
    pub fn revolved(profile: &[P2], closed: bool, turn: f64, segments: u32) -> Result<Polyhedron, String> {
        if profile.len() < 2 || profile.iter().any(|p| p.0 < -NEAR) {
            return Err("the profile is two points or more, all on one side of the axis".into());
        }
        if !turn.is_finite() || turn.abs() < 1. || turn.abs() > 360. {
            return Err(format!("it turns {turn}°; it turns between 1 and 360"));
        }
        let whole = turn.abs() > 359.999;
        let steps = ((f64::from(segments.clamp(3, MAX_SEGMENTS)) * turn.abs() / 360.).ceil() as u32).max(if whole { 3 } else { 1 });
        let mut out = Polyhedron::default();
        // A corner on the axis stays where it is as the profile turns.
        let on_axis = |p: &P2| p.0.abs() < NEAR;
        let mut rows: Vec<Vec<u32>> = Vec::new();
        for p in profile {
            let count = if on_axis(p) {
                1
            } else if whole {
                steps
            } else {
                steps + 1
            };
            let row = (0..count).map(|k| {
                let (s, c) = (turn * f64::from(k) / f64::from(steps)).to_radians().sin_cos();
                out.points.push(if count == 1 { [0., 0., p.1] } else { [p.0 * c, p.0 * s, p.1] });
                (out.points.len() - 1) as u32
            });
            rows.push(row.collect());
        }
        let at = |row: usize, k: u32| {
            let row = rows.get(row % rows.len());
            row.and_then(|r| r.get(k as usize % r.len().max(1))).copied().unwrap_or_default()
        };
        let spans = if closed { rows.len() } else { rows.len() - 1 };
        for i in 0..spans {
            for k in 0..steps {
                let mut ring = vec![at(i, k), at(i, k + 1), at(i + 1, k + 1), at(i + 1, k)];
                ring.dedup();
                if ring.first() == ring.last() {
                    ring.pop();
                }
                if ring.len() >= 3 {
                    out.faces.push(Face::of(ring));
                }
                if whole || k > 0 {
                    out.edges.push(Edge { ends: either(at(i, k), at(i + 1, k)), kind: EdgeKind::Soft });
                }
            }
        }
        let filled = closed || (profile.first().is_some_and(on_axis) && profile.last().is_some_and(on_axis));
        if filled && !whole {
            let cap = |k: u32| (0..rows.len()).map(|i| at(i, k)).collect::<Vec<u32>>();
            out.faces.push(Face::of(cap(0)));
            out.faces.push(Face::of(cap(steps).into_iter().rev().collect()));
        }
        out.tidy();
        out.merge();
        out.outward();
        out.check()?;
        Ok(out)
    }
}
