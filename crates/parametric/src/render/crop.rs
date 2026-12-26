//! A drawing cut to a rectangle of its pixels: an export of a region of a view. Lines are cut where they leave it, fills
//! are clipped to it and pictures cut to its pixels, and the view moves with it, so a pixel of what is left is still where
//! it was in the model.

use super::Prim;
use super::Rgb;
use super::View;

/// A convex drawing frame expressed in fractions of the placed rectangle.
/// The frame follows the placement on resize and rotates with its border.
pub struct FrameMask(Vec<(f32, f32)>);

impl FrameMask {
    pub fn new(view: View, polygon: &[crate::geom::P2]) -> Self {
        let mut points =
            polygon.iter().map(|p| (view.width as f32 * p.0 as f32, view.height as f32 * (1. - p.1 as f32))).collect::<Vec<_>>();
        let area: f32 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - a.1 * b.0).sum();
        if area < 0. {
            points.reverse();
        }
        Self(points)
    }

    pub fn border(&self, x: f32, y: f32) -> Vec<(f32, f32)> {
        self.0.iter().map(|p| (x + p.0, y + p.1)).collect()
    }

    fn sides(&self) -> impl Iterator<Item = impl Fn((f32, f32)) -> f32> + '_ {
        self.0
            .iter()
            .zip(self.0.iter().cycle().skip(1))
            .map(|(&a, &b)| move |p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0))
    }

    pub fn clip(&self, prim: Prim) -> Vec<Prim> {
        let at = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
        match prim {
            Prim::Text { fallback, .. } => fallback.into_iter().flat_map(|p| self.clip(p)).collect(),
            Prim::Fill { alpha, rings, color } => {
                let mut out = Vec::new();
                for mut ring in rings {
                    for side in self.sides() {
                        let Some(mut a) = ring.last().copied() else { break };

                        let mut next = Vec::with_capacity(ring.len() + 1);
                        for b in ring {
                            let x = side(a);
                            let y = side(b);
                            if (x < 0.) != (y < 0.) {
                                next.push(at(a, b, x / (x - y)));
                            }
                            if y >= 0. {
                                next.push(b);
                            }
                            a = b;
                        }
                        ring = next;
                    }
                    if ring.len() >= 3 {
                        out.push(ring);
                    }
                }
                if out.is_empty() { vec![] } else { vec![Prim::Fill { alpha, rings: out, color }] }
            }
            Prim::Line { mut pts, width, color, dash, closed } => {
                if self.sides().all(|side| pts.iter().all(|&p| side(p) >= 0.)) {
                    return vec![Prim::Line { pts, width, color, dash, closed }];
                }
                if closed && let Some(&a) = pts.first() {
                    pts.push(a);
                }
                let mut parts = Vec::new();
                let mut station = 0.;
                'edge: for pair in pts.windows(2) {
                    let start = station;
                    let length = (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
                    station += length;
                    let (mut lo, mut hi) = (0f32, 1f32);
                    for side in self.sides() {
                        let (x, y) = (side(pair[0]), side(pair[1]));
                        if x < 0. && y < 0. {
                            continue 'edge;
                        }
                        if x < 0. {
                            lo = lo.max(x / (x - y));
                        }
                        if y < 0. {
                            hi = hi.min(x / (x - y));
                        }
                    }
                    if lo < hi {
                        parts.extend(phased(
                            vec![at(pair[0], pair[1], lo), at(pair[0], pair[1], hi)],
                            f64::from(start + lo * length),
                            (width, color),
                            dash.as_deref(),
                        ));
                    }
                }
                parts
            }
            // Only 3D documents (vector primitives) accept this clip.
            Prim::Image { .. } => Vec::new(),
        }
    }
}

/// The part of segment `a`–`b` inside the box, as fractions along it (Liang–Barsky); none when none of it is.
fn clip_segment(a: (f32, f32), b: (f32, f32), lo: (f32, f32), hi: (f32, f32)) -> Option<(f32, f32)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [(-dx, a.0 - lo.0), (dx, hi.0 - a.0), (-dy, a.1 - lo.1), (dy, hi.1 - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((t0, t1))
}

/// A dashed line's dashes start with it, so the run's own would start where it does: the dashes of the cycle it begins in are
/// drawn as lines of their own, solid, and the rest of it is a dashed line that begins a cycle.
pub fn phased(pts: Vec<(f32, f32)>, at: f64, (width, color): (f32, Rgb), dash: Option<&[f32]>) -> Vec<Prim> {
    let line = |pts, dash: Option<&[f32]>| Prim::Line { pts, width, color, dash: dash.map(<[f32]>::to_vec), closed: false };
    let Some(base) = dash else { return vec![line(pts, None)] };
    // As SVG has it, an odd list goes round twice.
    let d: Vec<f32> = if base.len() % 2 == 1 { base.iter().chain(base).copied().collect() } else { base.to_vec() };
    let cycle: f32 = d.iter().sum();
    if !(cycle > 0.0 && cycle.is_finite() && d.iter().all(|x| x.is_finite() && *x >= 0.0)) {
        return vec![line(pts, dash)];
    }
    let phase = (at as f32).rem_euclid(cycle);
    if phase < 1e-3 || cycle - phase < 1e-3 {
        return vec![line(pts, dash)];
    }
    let total: f32 = pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    let head = (cycle - phase).min(total);
    let mut out = Vec::new();
    let mut pos = -phase;
    for (i, len) in d.iter().enumerate() {
        let (from, to) = (pos, pos + len);
        pos = to;
        if to < 0.0 || (to == 0.0 && *len > 0.0) {
            continue;
        }
        if from >= head {
            break;
        }
        if i % 2 == 0 {
            out.push(line(along(&pts, from.max(0.0), to.min(head)), None));
        }
    }
    if total > head + 1e-3 {
        out.push(line(along(&pts, head, total), dash));
    }
    out
}

/// The part of the polyline `pts` from `from` to `to` px along it.
fn along(pts: &[(f32, f32)], from: f32, to: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    let mut at = 0.0;
    for w in pts.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let len = (bx - ax).hypot(by - ay);
        if len > 0.0 && at + len >= from && at <= to {
            let at_t = |t: f32| (ax + (bx - ax) * t, ay + (by - ay) * t);
            let (t0, t1) = (((from - at) / len).clamp(0.0, 1.0), ((to - at) / len).clamp(0.0, 1.0));
            if out.is_empty() {
                out.push(at_t(t0));
            }
            out.push(at_t(t1));
        }
        at += len;
    }
    if out.len() < 2 {
        let p = out.first().copied().or_else(|| pts.first().copied()).unwrap_or_default();
        out = vec![p, p];
    }
    out
}

pub fn clipped_dash(
    pts: &[(f32, f32)],
    closed: bool,
    dash: Option<&[f32]>,
    width: f32,
    color: super::Rgb,
    lo: (f32, f32),
    hi: (f32, f32),
) -> Option<Vec<Prim>> {
    let dash = dash?;
    let mut out = Vec::new();
    let mut station = 0.;
    for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)).take(pts.len().saturating_sub(usize::from(!closed))) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if let Some((l, r)) = clip_segment(*a, *b, lo, hi) {
            let at = |t: f32| (a.0 + t * dx, a.1 + t * dy);
            out.extend(phased(vec![at(l), at(r)], f64::from(station + l * length), (width, color), Some(dash)));
        }
        station += length;
    }
    Some(out)
}

/// The pieces of a polyline inside the box, each a run of points.
pub fn clip_line(pts: &[(f32, f32)], closed: bool, lo: (f32, f32), hi: (f32, f32)) -> Vec<Vec<(f32, f32)>> {
    let at = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let mut ring = pts.to_vec();
    if closed && let Some(first) = pts.first() {
        ring.push(*first);
    }
    let mut pieces: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    for w in ring.windows(2) {
        let [a, b] = [w[0], w[1]];
        match clip_segment(a, b, lo, hi) {
            Some((t0, t1)) => {
                let (p, q) = (at(a, b, t0), at(a, b, t1));
                if current.last() != Some(&p) {
                    if current.len() > 1 {
                        pieces.push(std::mem::take(&mut current));
                    }
                    current = vec![p];
                }
                current.push(q);
                if t1 < 1.0 {
                    pieces.push(std::mem::take(&mut current));
                }
            }
            None => {
                if current.len() > 1 {
                    pieces.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        pieces.push(current);
    }
    pieces
}

/// A ring clipped to the box (Sutherland–Hodgman, one side at a time).
pub fn clip_ring(ring: &[(f32, f32)], lo: (f32, f32), hi: (f32, f32)) -> Vec<(f32, f32)> {
    let mut out = ring.to_vec();
    // Each side: the axis it cuts across, where, and whether the inside is above it (else below).
    let sides = [(0, lo.0, true), (0, hi.0, false), (1, lo.1, true), (1, hi.1, false)];
    for (axis, at, above) in sides {
        let inside = |p: (f32, f32)| {
            let c = if axis == 0 { p.0 } else { p.1 };
            if above { c >= at } else { c <= at }
        };
        let input = std::mem::take(&mut out);
        let Some(&last) = input.last() else { break };
        let cross = |a: (f32, f32), b: (f32, f32)| {
            let (ca, cb) = if axis == 0 { (a.0, b.0) } else { (a.1, b.1) };
            let t = if cb == ca { 0.0 } else { (at - ca) / (cb - ca) };
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let mut prev = last;
        for p in input {
            match (inside(p), inside(prev)) {
                (true, true) => out.push(p),
                (true, false) => {
                    out.push(cross(prev, p));
                    out.push(p);
                }
                (false, true) => out.push(cross(prev, p)),
                (false, false) => {}
            }
            prev = p;
        }
    }
    out
}

impl View {
    /// The same view of the rectangle `lo`–`hi` of its pixels, that rectangle's top left corner its own: each point of the
    /// model is where it was, `lo` pixels up and left.
    pub fn cropped(&self, lo: (f32, f32), hi: (f32, f32)) -> View {
        let (w, h) = ((hi.0 - lo.0).round().max(1.0), (hi.1 - lo.1).round().max(1.0));
        let centre = self.mm((lo.0 + w / 2.0, lo.1 + h / 2.0));
        View { cx: centre.0, cy: centre.1, width: w as u32, height: h as u32, ..*self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_outline_crossing_the_edge_is_left_as_the_runs_inside() {
        let ring = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let pieces = clip_line(&ring, true, (5.0, -1.0), (20.0, 20.0));
        // The square's right half: down its top from x 5, its right side, back along its bottom to x 5.
        assert_eq!(pieces, vec![vec![(5.0, 0.0), (10.0, 0.0), (10.0, 10.0), (5.0, 10.0)]]);
    }
}
