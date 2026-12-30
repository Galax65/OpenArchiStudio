//! Static cuts in wall coordinates. A cut moves with the wall, independently
//! of the roof or floor from which it may originally have been projected.
use super::{Bound, Model, P2, Plane, Wall, faces, geom};
use crate::model::WallTopCut;

impl WallTopCut {
    /// Rebase the local coordinates on a split or change of direction.
    pub fn rebase(&mut self, distance: f64, reverse_x: bool, reverse_y: bool) {
        self.height += self.along * distance;
        if let Some([nx, ny, lo, hi]) = &mut self.range {
            *lo -= *nx * distance;
            *hi -= *nx * distance;
            if reverse_x {
                *nx = -*nx;
            }
            if reverse_y {
                *ny = -*ny;
            }
        }
        if reverse_x {
            self.along = -self.along;
        }
        if reverse_y {
            self.across = -self.across;
        }
    }

    fn valid(&self) -> bool {
        let in_reach = |x: f64| x.abs() <= 1e9;
        in_reach(self.height)
            && self.along.hypot(self.across) <= 1000.
            && self.range.is_none_or(|[nx, ny, lo, hi]| (nx.hypot(ny) - 1.).abs() < 1e-8 && in_reach(lo) && in_reach(hi) && lo < hi)
    }
}

/// Check that the plane data is well formed and leaves a positive wall body.
pub fn check(m: &Model, w: &Wall) -> Result<(), &'static str> {
    if w.top_cuts.is_empty() {
        return Ok(());
    }
    if w.top_cuts.len() > 16 || w.top_cuts.iter().any(|c| !c.valid()) {
        return Err("expected up to 16 top cuts with a finite height, slopes and an optional unit direction and increasing limits");
    }
    if w.arc != 0.
        || w.slant != 0.
        || !w.profile.is_empty()
        || !w.plan_profile.is_empty()
        || w.attach_base.is_some()
        || w.attach_top.is_some()
        || w.panel_of.is_some()
        || crate::curtain::pattern(m, w).is_some()
    {
        return Err("top cuts need an upright straight basic wall without attachments or another profile");
    }
    if highest(m, w) <= m.own_base(w) + 1e-6 {
        return Err("the top cuts remove the entire wall");
    }
    Ok(())
}

pub(super) fn highest(m: &Model, w: &Wall) -> f64 {
    let top = limit(m, w);
    let (a, b) = faces(m, w);
    let axis = w.axis();
    let end = axis.length();
    let foot = vec![axis.at(0., b), axis.at(end, b), axis.at(end, a), axis.at(0., a)];
    let base = m.own_base(w);
    top.parts(foot)
        .into_iter()
        .map(|(ring, plane)| {
            let portion = geom::clip(&ring, |q| plane.at(q) - base);
            if geom::area(&portion).abs() > 1. { portion.into_iter().map(|q| plane.at(q)).fold(base, f64::max) } else { base }
        })
        .fold(base, f64::max)
}

fn substantial(ring: &[P2]) -> bool {
    ring.len() >= 3 && geom::area(ring).abs() > 1e-6
}

/// First divide at the limits of each strip. Within each convex region
/// the same planes apply. Intersect their lower envelope with the nominal
/// wall top, making disjoint pieces for Bound::parts and elevation views.
pub(super) fn limit(m: &Model, w: &Wall) -> Bound {
    let own = m.own_top(w);
    let delta = w.end - w.start;
    let u = delta.unit();
    let v = u.perp();
    let world = |x: f64, y: f64| u * x + v * y;
    let pad = (m.thickness(w) * 16.).max(1000.) + w.reference_offset.abs();
    let start = w.start - u * pad;
    let end = w.end + u * pad;
    let side = v * pad;
    let mut cells = vec![(vec![start - side, end - side, end + side, start + side], 0u16)];
    let mut planes = vec![Plane::flat(own)];
    // The limit also applies to a model undergoing validation.
    for (i, cut) in w.top_cuts.iter().take(16).enumerate() {
        let g = world(cut.along, cut.across);
        planes.push(Plane { z: m.own_base(w) + cut.height - g.dot(w.start), g });
        let Some([nx, ny, lo, hi]) = cut.range else {
            for (_, active) in &mut cells {
                *active |= 1 << i;
            }
            continue;
        };
        let normal = world(nx, ny);
        let distance = |q: P2| (q - w.start).dot(normal);
        let mut next = Vec::new();
        for (ring, active) in cells {
            for part in [geom::clip(&ring, |p| lo - distance(p)), geom::clip(&ring, |p| distance(p) - hi)] {
                if substantial(&part) {
                    next.push((part, active));
                }
            }
            let inside = geom::clip(&geom::clip(&ring, |p| distance(p) - lo), |p| hi - distance(p));
            if substantial(&inside) {
                next.push((inside, active | (1 << i)));
            }
        }
        cells = next;
    }
    let mut regions = Vec::new();
    for (ring, active) in cells {
        let applies = |i: usize| i == 0 || active & (1 << (i - 1)) != 0;
        for (i, &plane) in planes.iter().enumerate().skip(1).filter(|(i, _)| applies(*i)) {
            let mut part = ring.clone();
            for (j, &other) in planes.iter().enumerate() {
                if i == j || !applies(j) {
                    continue;
                }
                if plane == other && j < i {
                    part.clear();
                    break;
                }
                part = geom::clip(&part, |q| other.at(q) - plane.at(q));
                if !substantial(&part) {
                    break;
                }
            }
            if substantial(&part) {
                regions.push((part, plane));
            }
        }
    }
    Bound { own, regions }
}
