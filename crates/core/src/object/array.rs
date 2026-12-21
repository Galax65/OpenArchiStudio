//! Translational arrays of a single form in the object's local axes.
//! Each occurrence has its own outline, cuts, faces and volume.
use super::*;

const MAX_COPIES: usize = 4096;

impl Form {
    /// Each row gives the total number, including the seed, then the
    /// displacement to the next item. Combine rows as a Cartesian product.
    pub(super) fn offsets<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<P3>, String> {
        if self.repeat.is_empty() {
            return Ok(Vec::new());
        }
        if self.void || self.repeat.len() > 3 {
            return Err("only a solid form can repeat on up to three axes".into());
        }
        let mut offsets: Vec<P3> = vec![[0.; 3]];
        for [count, x, y, z] in &self.repeat {
            let n = num(count)?;
            if n.fract() != 0. || !(1.0..=256.).contains(&n) || offsets.len() * n as usize > MAX_COPIES {
                return Err("invalid form array count".into());
            }
            if n == 1. {
                continue;
            }
            let step = [num(x)?, num(y)?, num(z)?];
            if step.iter().all(|v| v.abs() < 1e-8) {
                return Err("zero form array spacing".into());
            }
            let base = offsets.len();
            for i in 1..n as usize {
                for j in 0..base {
                    let p = std::array::from_fn(|k| offsets[j][k] + i as f64 * step[k]);
                    if p.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
                        return Err("form array displacement out of range".into());
                    }
                    offsets.push(p);
                }
            }
        }
        offsets.remove(0);
        Ok(offsets)
    }
}

/// Limit the additional geometry across *all* array recipes in one evaluation.
pub(super) struct Budget {
    copies: usize,
    triangles: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self { copies: MAX_COPIES, triangles: MAX_TRIANGLES }
    }
}

impl Budget {
    pub(super) fn copy(&mut self, seed: &Piece, d: P3) -> Result<Piece, String> {
        self.copies = self.copies.checked_sub(1).ok_or("too many form copies")?;
        self.triangles = self.triangles.checked_sub(seed.tris.len()).ok_or("too many triangles in form arrays")?;
        let mut piece = seed.clone();
        for p in piece.tris.iter_mut().flatten() {
            for k in 0..3 {
                p[k] += d[k];
                if !p[k].is_finite() || p[k].abs() > MAX_COORD {
                    return Err("array member outside coordinate limits".into());
                }
            }
        }
        for p in piece.outline.iter_mut().chain(piece.holes.iter_mut().flatten()) {
            p.0 += d[0];
            p.1 += d[1];
        }
        piece.bottom += d[2];
        piece.top += d[2];
        Ok(piece)
    }
}

impl Piece {
    /// A picking or warning query identifies the editable seed by its
    /// index. Include all instances in this one query, retaining cap order.
    pub(super) fn selection(mut self, offsets: Vec<P3>) -> Result<Self, String> {
        if offsets.is_empty() {
            return Ok(self);
        }
        let mut budget = Budget::default();
        let mut caps = Vec::new();
        let mut sides = Vec::new();
        let mut top = self.top;
        let mut bottom = self.bottom;
        for d in offsets {
            let mut item = budget.copy(&self, d)?;
            bottom = bottom.min(item.bottom);
            top = top.max(item.top);
            sides.extend(item.tris.drain(item.caps..));
            caps.extend(item.tris);
        }
        sides.extend(self.tris.drain(self.caps..));
        self.tris.extend(caps);
        self.caps = self.tris.len();
        self.tris.extend(sides);
        self.bottom = bottom;
        self.top = top;
        self.outline = crate::geom::hull(self.tris.iter().flatten().map(|p| P2(p[0], p[1])).collect());
        self.holes.clear();
        self.round = false;
        Ok(self)
    }
}
