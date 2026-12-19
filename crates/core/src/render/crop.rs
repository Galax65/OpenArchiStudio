//! A drawing cut to a rectangle of its pixels: an export of a region of a view. Lines are cut where they leave it, fills
//! are clipped to it and pictures cut to its pixels, and the view moves with it, so a pixel of what is left is still where
//! it was in the model.

use super::{Drawing, Prim, Rgb, View};

/// A convex drawing frame expressed in fractions of the placed rectangle.
/// The frame follows the placement on resize and rotates with its border.
pub(crate) struct FrameMask(Vec<(f32, f32)>);

impl FrameMask {
    pub(crate) fn new(view: View, polygon: &[crate::geom::P2]) -> Self {
        let mut points =
            polygon.iter().map(|p| (view.width as f32 * p.0 as f32, view.height as f32 * (1. - p.1 as f32))).collect::<Vec<_>>();
        let area: f32 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - a.1 * b.0).sum();
        if area < 0. {
            points.reverse();
        }
        Self(points)
    }

    pub(crate) fn border(&self, x: f32, y: f32) -> Vec<(f32, f32)> {
        self.0.iter().map(|p| (x + p.0, y + p.1)).collect()
    }

    fn sides(&self) -> impl Iterator<Item = impl Fn((f32, f32)) -> f32> + '_ {
        self.0
            .iter()
            .zip(self.0.iter().cycle().skip(1))
            .map(|(&a, &b)| move |p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0))
    }

    pub(crate) fn clip(&self, prim: Prim) -> Vec<Prim> {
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
pub(super) fn phased(pts: Vec<(f32, f32)>, at: f64, (width, color): (f32, Rgb), dash: Option<&[f32]>) -> Vec<Prim> {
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

pub(super) fn clipped_dash(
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
fn clip_line(pts: &[(f32, f32)], closed: bool, lo: (f32, f32), hi: (f32, f32)) -> Vec<Vec<(f32, f32)>> {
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
fn clip_ring(ring: &[(f32, f32)], lo: (f32, f32), hi: (f32, f32)) -> Vec<(f32, f32)> {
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

impl Drawing {
    /// What of it lies in the rectangle `lo`–`hi` of its pixels, drawn with that rectangle's top left corner as its own:
    /// the drawing, and for each primitive of it the one it was cut from. `view` is the drawing's view made the same; another
    /// view of the same pixels (a plan's in the model) is moved with [`View::cropped`].
    pub fn cropped(&self, lo: (f32, f32), hi: (f32, f32)) -> (Drawing, Vec<usize>) {
        let mut d = Drawing::new(self.view.cropped(lo, hi));
        d.notes = self.notes.clone();
        d.weights = self.weights;
        d.k = self.k;
        let mut from = Vec::new();
        let shift = |p: (f32, f32)| (p.0 - lo.0, p.1 - lo.1);
        for label in &self.dimension_labels {
            let (x, y) = label.centre;
            if x >= lo.0 && x <= hi.0 && y >= lo.1 && y <= hi.1 {
                let mut label = label.clone();
                label.centre = shift(label.centre);
                label.station = shift(label.station);
                d.dimension_labels.push(label);
            }
        }
        let mut keep = |d: &mut Drawing, i: usize, p: Prim| {
            d.prims.push(p);
            d.owners.push(self.owners.get(i).copied().flatten());
            d.parts.push(self.parts.get(i).copied().unwrap_or_default());
            d.pens.push(self.pens.get(i).copied().flatten());
            from.push(i);
        };
        for (i, p) in self.prims.iter().enumerate() {
            match p {
                Prim::Text { frame, layout, fallback } => {
                    let mut raw = Drawing::new(self.view);
                    raw.prims = fallback.clone();
                    let (clipped, _) = raw.cropped(lo, hi);
                    if !clipped.prims.is_empty() {
                        let frame = super::NoteFrame { at: shift(frame.at), ..*frame };
                        keep(&mut d, i, Prim::Text { frame, layout: layout.clone(), fallback: clipped.prims });
                    }
                }
                Prim::Line { pts, width, color, dash, closed } => {
                    let inside = pts.iter().all(|q| q.0 >= lo.0 && q.0 <= hi.0 && q.1 >= lo.1 && q.1 <= hi.1);
                    if inside {
                        let pts = pts.iter().map(|q| shift(*q)).collect();
                        keep(&mut d, i, Prim::Line { pts, width: *width, color: *color, dash: dash.clone(), closed: *closed });
                        continue;
                    }
                    if let Some(parts) = clipped_dash(pts, *closed, dash.as_deref(), *width, *color, lo, hi) {
                        for part in parts {
                            keep(&mut d, i, part.moved(-lo.0, -lo.1));
                        }
                        continue;
                    }
                    for piece in clip_line(pts, *closed, lo, hi) {
                        let pts = piece.into_iter().map(shift).collect();
                        keep(&mut d, i, Prim::Line { pts, width: *width, color: *color, dash: dash.clone(), closed: false });
                    }
                }
                Prim::Fill { alpha, rings, color } => {
                    let rings: Vec<Vec<(f32, f32)>> = rings
                        .iter()
                        .map(|r| clip_ring(r, lo, hi))
                        .filter(|r| r.len() > 2)
                        .map(|r| r.into_iter().map(shift).collect())
                        .collect();
                    if !rings.is_empty() {
                        keep(&mut d, i, Prim::Fill { alpha: *alpha, rings, color: *color });
                    }
                }
                Prim::Image { at, width, height, rgba, ink, angle, source } => {
                    // The picture's pixels inside, whole ones.
                    let x0 = (lo.0 - at.0).floor().max(0.0) as u32;
                    let y0 = (lo.1 - at.1).floor().max(0.0) as u32;
                    let x1 = ((hi.0 - at.0).ceil().max(0.0) as u32).min(*width);
                    let y1 = ((hi.1 - at.1).ceil().max(0.0) as u32).min(*height);
                    if x0 >= x1 || y0 >= y1 || rgba.len() != (*width as usize) * (*height as usize) * 4 {
                        continue;
                    }
                    let (w, h) = (x1 - x0, y1 - y0);
                    let mut px = Vec::with_capacity((w * h * 4) as usize);
                    for row in y0..y1 {
                        let start = ((row * width + x0) * 4) as usize;
                        px.extend_from_slice(rgba.get(start..start + (w * 4) as usize).unwrap_or_default());
                    }
                    let at = shift((at.0 + x0 as f32, at.1 + y0 as f32));
                    let source = source.clone().map(|s| s.cropped(x0, y0));
                    keep(&mut d, i, Prim::Image { at, width: w, height: h, rgba: px, ink: *ink, angle: *angle, source });
                }
            }
        }
        (d, from)
    }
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
    use crate::geom::P2;
    #[test]
    fn centre_line_balances_long_ends_and_keeps_the_short_dash_at_a_crop() {
        let mut d = Drawing::new(View { width: 120, height: 20, scale: 1., cx: 0., cy: 0., angle: 0. });
        let ink = Rgb(0, 0, 0);
        let dash = [12., 3., 2., 3.];
        assert!(d.balanced_dashes(&[(0., 0.), (78., 0.)], Some(&dash), 1., ink, None));
        let spans: Vec<_> = d
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Line { pts, .. } => Some((pts[0].0.round(), pts[1].0.round())),
                _ => None,
            })
            .collect();
        assert_eq!(spans, [(0., 5.), (8., 10.), (13., 70.), (73., 78.)]);
        let parts = clipped_dash(&[(0., 0.), (80., 0.)], false, Some(&dash), 1., ink, (16., -1.), (40., 1.)).unwrap();
        assert!(matches!(&parts[0], Prim::Line { pts, dash: None, .. } if pts == &[(16., 0.), (17., 0.)]));
    }

    #[test]
    fn a_crop_cuts_lines_and_fills_at_its_edge_and_keeps_the_model_where_it_was() {
        let view = View { angle: 30.0, scale: 0.1, cx: 500.0, cy: 200.0, width: 400, height: 300 };
        let mut d = Drawing::new(view);
        // A line across the whole drawing, a square half in, and one wholly out.
        d.push(Prim::Line { pts: vec![(0.0, 150.0), (400.0, 150.0)], width: 1.0, color: Rgb(0, 0, 0), dash: None, closed: false });
        d.push(Prim::Fill {
            alpha: 255,
            rings: vec![vec![(50.0, 50.0), (150.0, 50.0), (150.0, 150.0), (50.0, 150.0)]],
            color: Rgb(9, 9, 9),
        });
        d.push(Prim::Fill { alpha: 255, rings: vec![vec![(350.0, 0.0), (390.0, 0.0), (390.0, 40.0)]], color: Rgb(9, 9, 9) });
        let (c, from) = d.cropped((100.0, 100.0), (300.0, 200.0));
        assert_eq!(from, vec![0, 1], "what lies outside is gone");
        assert_eq!((c.view.width, c.view.height), (200, 100));
        match &c.prims[0] {
            Prim::Line { pts, .. } => assert_eq!(pts, &vec![(0.0, 50.0), (200.0, 50.0)]),
            _ => panic!("not what was cut"),
        }
        match &c.prims[1] {
            Prim::Fill { rings, .. } => {
                let xs: Vec<f32> = rings[0].iter().map(|p| p.0).collect();
                assert!(xs.iter().all(|x| (0.0..=50.0).contains(x)), "{rings:?}");
            }
            _ => panic!("not what was cut"),
        }
        // A point of the model is at the same place in both, the crop's corner off.
        let p = P2(520.0, 180.0);
        let (a, b) = (view.px(p), c.view.px(p));
        assert!((a.0 - 100.0 - b.0).abs() < 1e-3 && (a.1 - 100.0 - b.1).abs() < 1e-3, "{a:?} {b:?}");
    }

    #[test]
    fn a_closed_outline_crossing_the_edge_is_left_as_the_runs_inside() {
        let ring = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let pieces = clip_line(&ring, true, (5.0, -1.0), (20.0, 20.0));
        // The square's right half: down its top from x 5, its right side, back along its bottom to x 5.
        assert_eq!(pieces, vec![vec![(5.0, 0.0), (10.0, 0.0), (10.0, 10.0), (5.0, 10.0)]]);
    }
}
