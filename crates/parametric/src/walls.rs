//! What `walls` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
pub use openarchistudio_formats::walls::*;

/// A plane over the plan: its height at `q` is `z + g.0 · q.0 + g.1 · q.1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub z: f64,
    pub g: P2,
}

impl Plane {
    pub fn flat(z: f64) -> Plane {
        Plane { z, g: P2(0.0, 0.0) }
    }

    pub fn at(&self, q: P2) -> f64 {
        self.z + self.g.dot(q)
    }

    /// `ring` lifted onto it: points `[x, y, z]`.
    pub fn lift(&self, ring: &[P2]) -> Vec<[f64; 3]> {
        ring.iter().map(|q| [q.0, q.1, self.at(*q)]).collect()
    }

    /// The plane a flat polygon in space lies in, by Newell's normal; none for an upright one.
    pub fn of(face: &[[f64; 3]]) -> Option<Plane> {
        let n = face.iter().zip(face.iter().cycle().skip(1)).fold([0.0; 3], |n, (a, b)| {
            [n[0] + (a[1] - b[1]) * (a[2] + b[2]), n[1] + (a[2] - b[2]) * (a[0] + b[0]), n[2] + (a[0] - b[0]) * (a[1] + b[1])]
        });
        let o = face.first()?;
        (n[2].abs() > 1e-9).then(|| {
            let g = P2(-n[0] / n[2], -n[1] / n[2]);
            Plane { z: o[2] - g.0 * o[0] - g.1 * o[1], g }
        })
    }
}
