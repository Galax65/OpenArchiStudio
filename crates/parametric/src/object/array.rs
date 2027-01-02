//! Arrays of corners, solids and plan symbols in the object's local axes.
//! Each occurrence has its own outline, cuts, faces and volume.

use super::*;

mod runs;
pub use runs::{ProfileRow, ProfileStep, Radial};

const MAX_COPIES: usize = 4096;

/// The most points the arrays of an object's plan symbols add.
pub(super) const MAX_POINTS: usize = 100_000;

/// Where the copies stand from the seed. Each row gives the total number, including the seed, then the displacement to the next
/// item along x, y and, for a form, z. Rows combine as a Cartesian product.
fn offsets<'a, const N: usize>(rows: &'a [[Expr; N]], mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<P3>, String> {
    let mut offsets: Vec<P3> = vec![[0.; 3]];
    for (count, by) in rows.iter().filter_map(|row| row.split_first()) {
        let n = num(count)?;
        if n.fract() != 0. || !(1.0..=256.).contains(&n) || offsets.len() * n as usize > MAX_COPIES {
            return Err("invalid array count".into());
        }
        // The spacing of a single item is nobody's.
        if n == 1. {
            continue;
        }
        let mut step = [0.; 3];
        for (step, by) in step.iter_mut().zip(by) {
            *step = num(by)?;
        }
        if step.iter().all(|v| v.abs() < 1e-8) {
            return Err("zero array spacing".into());
        }
        let base = offsets.len();
        for i in 1..n as usize {
            for j in 0..base {
                let p = std::array::from_fn(|k| offsets[j][k] + i as f64 * step[k]);
                if p.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
                    return Err("array displacement out of range".into());
                }
                offsets.push(p);
            }
        }
    }
    offsets.remove(0);
    Ok(offsets)
}

impl Form {
    pub(super) fn check_repeat(&self) -> Result<(), String> {
        self.check_rows()?;
        if self.repeat.len() > 3 {
            return Err("a form can repeat on up to three axes".into());
        }
        // Subtracting a row means subtracting its members in order. A
        // repeated intersection would instead need their union first.
        if self.void
            && !self.repeat.is_empty()
            && (self.cuts() != Cuts::Forms || self.reach.is_some() || self.inside || !self.group.is_empty())
        {
            return Err("only a finite, untrimmed void subtracting from forms alone can repeat".into());
        }
        Ok(())
    }

    /// Where the copies of its array stand from it.
    pub(super) fn offsets<'a>(&'a self, num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<P3>, String> {
        self.check_repeat()?;
        offsets(&self.repeat, num)
    }
}

impl Symbol {
    /// As many rows as its array has at most.
    pub(super) const AXES: usize = 2;

    /// The copies of `seed`, its own mark, that its array draws; `left`, how many points the object's arrays may still draw.
    pub(super) fn copies<'a>(
        &'a self,
        seed: &Mark,
        left: &mut usize,
        num: impl FnMut(&'a Expr) -> Result<f64, String>,
    ) -> Result<Vec<Mark>, String> {
        if self.repeat.is_empty() {
            return Ok(Vec::new());
        }
        if self.repeat.len() > Self::AXES {
            return Err(format!("it repeats on up to {} axes", Self::AXES));
        }
        let offsets = offsets(&self.repeat, num)?;
        *left = left.checked_sub(offsets.len() * seed.points().len()).ok_or("too many points in symbol arrays")?;
        let copies: Vec<Mark> = offsets.iter().map(|d| seed.map(|p| P2(p.0 + d[0], p.1 + d[1]))).collect();
        if copies.iter().flat_map(Mark::points).any(|p| !(p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD)) {
            return Err("array member outside coordinate limits".into());
        }
        Ok(copies)
    }
}

/// Limit the additional geometry across *all* array recipes in one evaluation.
pub struct Budget {
    copies: usize,
    triangles: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self { copies: MAX_COPIES, triangles: MAX_TRIANGLES }
    }
}

impl Budget {
    pub(super) fn turn(&mut self, seed: &Piece, frame: Frame) -> Result<Piece, String> {
        let mut member = self.copy(seed, [0.; 3])?;
        frame.place(&mut member)?;
        Ok(member)
    }

    /// Copy the geometry. The kernel places the projection for a rendered
    /// solid, while selection only collects the translated triangles.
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
    pub(super) fn selection(mut self, offsets: Vec<P3>, turns: Vec<Frame>) -> Result<Self, String> {
        if offsets.is_empty() && turns.is_empty() {
            return Ok(self);
        }
        let mut budget = Budget::default();
        let mut caps = Vec::new();
        let mut sides = Vec::new();
        let mut top = self.top;
        let mut bottom = self.bottom;
        let mut append = |mut item: Piece| {
            bottom = bottom.min(item.bottom);
            top = top.max(item.top);
            sides.extend(item.tris.drain(item.caps..));
            caps.extend(item.tris);
        };
        for d in offsets {
            append(budget.copy(&self, d)?);
        }
        for frame in turns {
            append(budget.turn(&self, frame)?);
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
