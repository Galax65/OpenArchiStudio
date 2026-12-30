//! A drawing cut to a rectangle or a sheet frame. Lines are cut where they leave it, fills
//! are clipped to it and pictures cut to its pixels, and the view moves with it, so a pixel of what is left is still where
//! it was in the model.

use super::Prim;
use super::Rgb;
use super::View;

use crate::geom::{self, P2};

/// A drawing frame expressed in fractions of the placed rectangle.
/// The frame follows the placement on resize and rotates with its border.
pub struct FrameMask {
    outline: Vec<P2>,
    /// Disjoint, counter-clockwise pieces, shared by every primitive in the placement.
    pieces: Vec<Vec<P2>>,
}

impl FrameMask {
    pub fn validate(polygon: &[P2], convex_only: bool) -> Result<(), &'static str> {
        if !(3..=128).contains(&polygon.len()) || polygon.iter().any(|p| !(0.0..=1.0).contains(&p.0) || !(0.0..=1.0).contains(&p.1)) {
            return Err("invalid drawing frame");
        }
        let n = polygon.len();
        for (i, (a, b)) in geom::ring_edges(polygon).enumerate() {
            if a.dist(b) < 1e-8 {
                return Err("empty polygon edge");
            }
            for (j, (p, q)) in geom::ring_edges(polygon).enumerate() {
                if i == j || (i + 1) % n == j {
                    continue;
                }
                // A corner on a non-incident edge also catches repeated vertices
                // and edges that fold back on themselves without crossing.
                if geom::dist_to_segment(p, a, b) < 1e-10 || ((j + 1) % n != i && geom::crossing(a, b, p, q).is_some()) {
                    return Err("the drawing frame crosses itself");
                }
            }
        }
        let area = geom::area(polygon);
        if area.abs() < 1e-10 {
            return Err("empty drawing frame");
        }
        if !convex(polygon) {
            if convex_only {
                return Err("the drawing frame must be convex");
            }
            let covered = triangles(polygon).iter().map(|t| geom::area(&t.map(|i| polygon[i]))).sum::<f64>();
            if (area.abs() - covered).abs() > 1e-10 {
                return Err("incomplete drawing frame");
            }
        }
        Ok(())
    }

    pub fn new(view: View, polygon: &[P2]) -> Self {
        let outline = polygon.iter().map(|p| P2(f64::from(view.width) * p.0, f64::from(view.height) * (1. - p.1))).collect::<Vec<_>>();
        let pieces = if convex(polygon) {
            let mut ring = outline.clone();
            if geom::area(&ring) < 0. {
                ring.reverse();
            }
            vec![ring]
        } else {
            // The change from paper to screen reverses winding.
            triangles(polygon).into_iter().map(|[a, b, c]| vec![outline[c], outline[b], outline[a]]).collect()
        };
        Self { outline, pieces }
    }

    pub fn border(&self, x: f32, y: f32) -> Vec<(f32, f32)> {
        self.outline.iter().map(|p| (x + p.0 as f32, y + p.1 as f32)).collect()
    }

    pub fn clip(&self, prim: Prim) -> Vec<Prim> {
        let point = |p: &(f32, f32)| P2(f64::from(p.0), f64::from(p.1));
        let px = |p: P2| (p.0 as f32, p.1 as f32);
        let inside = |pts: &[(f32, f32)]| {
            self.pieces.iter().any(|part| geom::ring_edges(part).all(|(a, b)| pts.iter().all(|p| (b - a).cross(point(p) - a) >= 0.)))
        };
        match prim {
            Prim::Text { fallback, .. } => fallback.into_iter().flat_map(|p| self.clip(p)).collect(),
            Prim::Fill { alpha, rings, color } => {
                let mut out = Vec::new();
                for ring in rings {
                    if inside(&ring) {
                        out.push(ring);
                        continue;
                    }
                    let pts = ring.iter().map(point).collect::<Vec<_>>();
                    for part in &self.pieces {
                        let mut cut = pts.clone();
                        for (a, b) in geom::ring_edges(part) {
                            cut = geom::clip(&cut, |p| (b - a).cross(p - a));
                            if cut.len() < 3 {
                                break;
                            }
                        }
                        if cut.len() >= 3 {
                            out.push(cut.into_iter().map(px).collect());
                        }
                    }
                }
                // Keep all rings in one even-odd fill so holes and opacity
                // are shared across the internal edges of the pieces.
                if out.is_empty() { vec![] } else { vec![Prim::Fill { alpha, rings: out, color }] }
            }
            Prim::Line { mut pts, width, color, dash, closed } => {
                if inside(&pts) {
                    return vec![Prim::Line { pts, width, color, dash, closed }];
                }
                if closed && let Some(&a) = pts.first() {
                    pts.push(a);
                }
                let mut parts = Vec::new();
                let mut station = 0.;
                let mut spans = Vec::new();
                for pair in pts.windows(2) {
                    let (a, b) = (point(&pair[0]), point(&pair[1]));
                    let length = a.dist(b);
                    spans.clear();
                    spans.extend(self.pieces.iter().filter_map(|part| segment_in(part, a, b)));
                    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                    // A stroke on an internal diagonal belongs to both
                    // triangles. Join intervals before computing the dashes.
                    let mut spans = spans.iter().copied().peekable();
                    while let Some((lo, mut hi)) = spans.next() {
                        while let Some((_, end)) = spans.next_if(|(start, _)| *start <= hi + 1e-10) {
                            hi = hi.max(end);
                        }
                        let line = vec![px(a + (b - a) * lo), px(a + (b - a) * hi)];
                        parts.extend(phased(line, station + lo * length, (width, color), dash.as_deref()));
                    }
                    station += length;
                }
                parts
            }
            Prim::Image { at, width, height, mut rgba, ink, angle, mut source } => {
                if width == 0 || height == 0 || u64::from(width) * u64::from(height) != (rgba.len() / 4) as u64 {
                    return Vec::new();
                }
                if self.mask_image(point(&at), width, height, angle, &mut rgba) {
                    // A vector exporter may substitute the original picture.
                    // After cutting through it only the masked pixels are valid.
                    source = None;
                }
                vec![Prim::Image { at, width, height, rgba, ink, angle, source }]
            }
        }
    }

    /// Intersect the frame with each row of pixel centres, in the unturned
    /// image's coordinates. Outside pixels become transparent on the sheet.
    fn mask_image(&self, at: P2, width: u32, height: u32, angle: f32, rgba: &mut [u8]) -> bool {
        let (sin, cos) = super::snap_sin_cos(angle.sin_cos());
        let (sin, cos) = (f64::from(sin), f64::from(cos));
        let centre = P2(f64::from(width) / 2., f64::from(height) / 2.);
        let frame = self
            .outline
            .iter()
            .map(|p| {
                let P2(x, y) = *p - at - centre;
                centre + P2(x * cos + y * sin, y * cos - x * sin)
            })
            .collect::<Vec<_>>();
        let mut cuts = Vec::new();
        let mut changed = false;
        for (i, row) in rgba.chunks_exact_mut(width as usize * 4).enumerate() {
            let y = i as f64 + 0.5;
            cuts.clear();
            for (a, b) in geom::ring_edges(&frame) {
                if (a.1 > y) != (b.1 > y) {
                    let x = a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1);
                    cuts.push((x - 0.5).ceil().clamp(0., f64::from(width)) as usize * 4);
                }
            }
            cuts.sort_unstable();
            let mut from = 0;
            for &[left, right] in cuts.as_chunks::<2>().0 {
                if left > from {
                    row[from..left].fill(0);
                    changed = true;
                }
                from = right;
            }
            if from < row.len() {
                row[from..].fill(0);
                changed = true;
            }
        }
        changed
    }
}

fn convex(polygon: &[P2]) -> bool {
    let sign = geom::area(polygon).signum();
    geom::ring_edges(polygon).all(|(a, b)| polygon.iter().all(|p| sign * (b - a).cross(*p - a) >= -1e-10))
}

fn triangles(polygon: &[P2]) -> Vec<[usize; 3]> {
    // The geometry library merges neighbouring points within a micron
    // in model coordinates. A frame's coordinates are fractions instead.
    geom::triangulate(&polygon.iter().map(|p| *p * 1000.).collect::<Vec<_>>())
}

fn segment_in(part: &[P2], a: P2, b: P2) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (0f64, 1f64);
    for (p, q) in geom::ring_edges(part) {
        let (x, y) = ((q - p).cross(a - p), (q - p).cross(b - p));
        if x < 0. && y < 0. {
            return None;
        }
        if x < 0. {
            lo = lo.max(x / (x - y));
        }
        if y < 0. {
            hi = hi.min(x / (x - y));
        }
    }
    (lo < hi).then_some((lo, hi))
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

    fn recessed_frame() -> [P2; 8] {
        [P2(0., 0.), P2(1., 0.), P2(1., 1.), P2(0.75, 1.), P2(0.75, 0.25), P2(0.25, 0.25), P2(0.25, 1.), P2(0., 1.)]
    }

    #[test]
    fn a_plan_frame_may_recess_but_never_cross_touch_or_double_back() {
        let frame = recessed_frame();
        assert!(FrameMask::validate(&frame, false).is_ok());
        assert!(FrameMask::validate(&frame, true).is_err());
        let mut reversed = frame;
        reversed.reverse();
        assert!(FrameMask::validate(&reversed, false).is_ok());
        for bad in [
            vec![P2(0., 0.), P2(1., 0.8), P2(1., 0.), P2(0., 1.)],
            vec![P2(0., 0.), P2(1., 0.), P2(1., 1.), P2(0.5, 0.), P2(0., 1.)],
            vec![P2(0., 0.), P2(1., 0.), P2(0.5, 0.), P2(0., 1.)],
            vec![P2(0., 0.), P2(1., 0.), P2(1., 1.), P2(0., 0.)],
            vec![P2(0., 0.), P2(1., 0.), P2(0., 1.01)],
        ] {
            assert!(FrameMask::validate(&bad, false).is_err());
        }
    }

    #[test]
    fn a_plan_frame_splits_strokes_and_masks_turned_pictures_at_pixel_centres() {
        let mask = FrameMask::new(View { width: 8, height: 8, scale: 1., cx: 0., cy: 0., angle: 0. }, &recessed_frame());
        let stroke = |y| Prim::Line { pts: vec![(-1., y), (9., y)], color: Rgb(0, 0, 0), width: 1., dash: None, closed: false };
        assert_eq!(
            mask.clip(stroke(3.)).iter().map(Prim::points).collect::<Vec<_>>(),
            vec![vec![(0., 3.), (2., 3.)], vec![(6., 3.), (8., 3.)]]
        );
        assert_eq!(mask.clip(stroke(7.)).len(), 1);
        let picture = Prim::Image {
            at: (0., 0.),
            width: 8,
            height: 8,
            rgba: vec![255; 8 * 8 * 4],
            ink: false,
            angle: std::f32::consts::FRAC_PI_2,
            source: Some(Box::new(super::super::PictureSource { data: Default::default(), rect: [0., 0., 8., 8.], canvas: None })),
        };
        let result = mask.clip(picture);
        assert_eq!(result.len(), 1);
        assert!(matches!(&result[0], Prim::Image { rgba, source: None, .. }
            if rgba.as_chunks::<4>().0.iter().enumerate().all(|(i, p)| (p[3] == 0) == ((2..6).contains(&(i / 8)) && i % 8 < 6))));
    }

    #[test]
    fn a_closed_outline_crossing_the_edge_is_left_as_the_runs_inside() {
        let ring = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let pieces = clip_line(&ring, true, (5.0, -1.0), (20.0, 20.0));
        // The square's right half: down its top from x 5, its right side, back along its bottom to x 5.
        assert_eq!(pieces, vec![vec![(5.0, 0.0), (10.0, 0.0), (10.0, 10.0), (5.0, 10.0)]]);
    }
}
