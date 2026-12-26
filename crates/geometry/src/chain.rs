//! What `chain` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;

/// A point the chain builder can measure in: a plan point or a 3D point.
pub trait ChainPoint: Copy + PartialEq {
    fn distance(self, other: Self) -> f64;
    fn dot(self, other: Self) -> f64;
    fn sub(self, other: Self) -> Self;
    fn scale(self, other: f64) -> Self;
    fn is_finite(self) -> bool;
    fn cell(self, size: f64) -> (i64, i64, i64);

    fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    fn unit(self) -> Self {
        let l = self.length();
        if l > 1e-12 && l.is_finite() { self.scale(1.0 / l) } else { self }
    }
}

impl ChainPoint for P2 {
    fn distance(self, other: Self) -> f64 {
        self.dist(other)
    }

    fn dot(self, other: Self) -> f64 {
        self.dot(other)
    }

    fn sub(self, other: Self) -> Self {
        self - other
    }

    fn scale(self, k: f64) -> Self {
        self * k
    }

    fn is_finite(self) -> bool {
        self.is_finite()
    }

    fn cell(self, size: f64) -> (i64, i64, i64) {
        (cell_of(self.0, size), cell_of(self.1, size), 0)
    }
}

impl ChainPoint for [f64; 3] {
    fn distance(self, other: Self) -> f64 {
        let d = self.sub(other);
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    fn dot(self, other: Self) -> f64 {
        self[0] * other[0] + self[1] * other[1] + self[2] * other[2]
    }

    fn sub(self, other: Self) -> Self {
        [self[0] - other[0], self[1] - other[1], self[2] - other[2]]
    }

    fn scale(self, k: f64) -> Self {
        [self[0] * k, self[1] * k, self[2] * k]
    }

    fn is_finite(self) -> bool {
        self.iter().all(|v| v.is_finite())
    }

    fn cell(self, size: f64) -> (i64, i64, i64) {
        (cell_of(self[0], size), cell_of(self[1], size), cell_of(self[2], size))
    }
}

fn cell_of(v: f64, size: f64) -> i64 {
    let v = if v.is_finite() { v } else { 0.0 };
    (v / size).floor() as i64
}
