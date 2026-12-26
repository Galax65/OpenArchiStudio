//! What `bounds` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::view3d::P3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bounds {
    /// The id is absent from this model.
    Empty,
    /// Unsupported geometry, a missing definition, or non-finite arithmetic.
    Unknown,
    Box([P3; 2]),
}

pub fn padded(points: impl Iterator<Item = P3>) -> Bounds {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        if !p.iter().all(|v| v.is_finite()) {
            return Bounds::Unknown;
        }
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    for i in 0..3 {
        let margin = 32.0 * f64::EPSILON * lo[i].abs().max(hi[i].abs()) + 1e-9;
        lo[i] -= margin;
        hi[i] += margin;
    }
    if lo.iter().chain(&hi).all(|v| v.is_finite()) { Bounds::Box([lo, hi]) } else { Bounds::Unknown }
}
