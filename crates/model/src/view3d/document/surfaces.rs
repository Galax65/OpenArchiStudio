//! What `view3d::document::surfaces` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use super::super::FLUSH;
use super::Face;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;

// Subtract one projected face from a farther polygon. Each cut leaves a
// convex remainder and one outside piece, so there is no paint-order
// assumption for inclined faces or intersecting parts.
pub type Ring = Vec<P3>;

pub fn split_ring(ring: Ring, distance: impl Fn(P3) -> f64) -> (Ring, Ring) {
    let mut positive = Vec::new();
    let mut negative = Vec::new();
    let Some(mut a) = ring.last().copied() else { return (positive, negative) };
    let mut x = distance(a);
    for b in ring {
        let y = distance(b);
        if (x < 0.) != (y < 0.) {
            let p = add(a, mul(sub(b, a), x / (x - y)));
            positive.push(p);
            negative.push(p);
        }
        if y >= 0. {
            positive.push(b);
        } else {
            negative.push(b);
        }
        a = b;
        x = y;
    }
    (positive, negative)
}

pub fn extent(r: &[P3]) -> [P3; 2] {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in r {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    [lo, hi]
}

impl Face {
    // Interpenetrating solids have no mesh edge at the change of material.
    // Intersect one triangle with the other plane, then clip to that triangle.
    // Shared mesh edges and coplanar faces belong to the regular edge pass.
    pub fn crossing(&self, other: &Self, join: bool) -> Option<[P3; 2]> {
        let distances = |a: &Self, b: &Self| a.p.map(|p| dot(b.normal, sub(p, b.p[0])));
        let d = distances(self, other);
        let e = distances(other, self);
        // A seam can be visible only if each face emerges in front of the
        // other. A vertical end underneath a flush worktop fails this test.
        let threshold = |face: &Self| if join { face.flush } else { FLUSH };
        if !d.iter().any(|&v| v > threshold(other)) || !e.iter().any(|&v| v > threshold(self)) {
            return None;
        }
        // At a shallow overlap both mesh edges may already be hidden.
        // Match the depth test in covers() on the obscured side only.
        // Both exposed sides must still extend beyond the flush tolerance.
        let obscured = |d: [f64; 3]| d.iter().any(|&v| v < -super::OCCLUSION_DEPTH);
        let (a, b, d) = if obscured(d) {
            (self, other, d)
        } else {
            if !obscured(e) {
                return None;
            }
            (other, self, e)
        };
        let mut points = (0..3).filter_map(|i| {
            let j = (i + 1) % 3;
            if (d[i] < 0.) == (d[j] < 0.) {
                return None;
            }
            Some(add(a.p[i], mul(sub(a.p[j], a.p[i]), d[i] / (d[i] - d[j]))))
        });
        let line = [points.next()?, points.next()?];
        let t = b.inside(line, [0., 1.])?;
        let delta = sub(line[1], line[0]);
        ((t[1] - t[0]) * delta[0].hypot(delta[1]) > 1e-4).then(|| t.map(|s| add(line[0], mul(delta, s))))
    }

    pub fn subtract(&self, mut ring: Ring, out: &mut Vec<Ring>, bias: f64) -> Option<Ring> {
        // Most fragments no longer meet this occluder. Reject them
        // before cutting by its three infinite edge lines.
        let [lo, hi] = extent(&ring);
        if (0..2).any(|i| self.p.iter().all(|p| p[i] <= lo[i]) || self.p.iter().all(|p| p[i] >= hi[i])) {
            out.push(ring);
            return None;
        }
        let depth = |p| dot(self.normal, sub(self.p[0], p)) + bias;
        if ring.iter().all(|&p| depth(p) <= 0.) {
            out.push(ring);
            return None;
        }
        let sign = cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0]))[2].signum();
        let side = |j: usize, p: P3| sign * cross(sub(self.p[(j + 1) % 3], self.p[j]), sub(p, self.p[j]))[2];
        if (0..3).any(|j| ring.iter().all(|&p| side(j, p) <= 1e-8)) {
            out.push(ring);
            return None;
        }
        for j in 0..4 {
            let (inside, outside) = split_ring(ring, |p| if j == 3 { depth(p) } else { side(j, p) });
            if outside.len() >= 3 {
                out.push(outside);
            }
            if inside.len() < 3 {
                return None;
            }
            ring = inside;
        }
        Some(ring)
    }
}
