//! Local preview of a dragged surface, adapted from BIMCraft 170e1cbcf9 (MIT).
//! Only the temporary overlay is local. Committing always uses the complete surface.
//! If a circumcircle could contain an omitted point, grow the patch or use the full triangulation.
use crate::geom::{self, P2};
use crate::model::{Floor, Model, Shape, ShapePoint, SplitLine, TOL};
use std::collections::HashSet;
type P3 = [f64; 3];

const FEWEST: usize = 1500;
const MOST_MOVED: usize = 64;

impl Model {
    /// New creases to draw over the existing surface during a plan or 3D drag.
    pub fn preview_creases(&self, was: &Floor, held: &Floor) -> Vec<[P3; 2]> {
        if was.shape == held.shape && was.boundary == held.boundary && was.openings == held.openings {
            return Vec::new();
        }
        if let Some(patch) = around(was, held) {
            // Temporary surfaces do not displace the real ones in the project's shared cache.
            let scratch = super::Kept::default();
            let lines = |f: &Floor| {
                let top = scratch.top(f, &f.openings, self.floor_top(f));
                Some(Model::creases_of(top.as_ref().as_ref().ok()?))
            };
            if let (Some(a), Some(b)) = (lines(&patch.was), lines(&patch.held)) {
                let bits = |p: P2| (p.0.to_bits(), p.1.to_bits());
                let edge = |a: P2, b: P2| (bits(a).min(bits(b)), bits(a).max(bits(b)));
                let sides: HashSet<_> = patch.differ.iter().flat_map(|t| geom::ring_edges(t).map(|(a, b)| edge(a, b))).collect();
                let mut lines = fresh(&a, b);
                lines.retain(|[a, b]| sides.contains(&edge(P2(a[0], a[1]), P2(b[0], b[1]))));
                return lines;
            }
        }
        self.shape_creases(held)
    }
}

/// How far `p` lies from the segment from `a` to `b`, in space.
fn off(p: P3, [a, b]: &[P3; 2]) -> f64 {
    let d = [0, 1, 2].map(|k| b[k] - a[k]);
    let long: f64 = d.iter().map(|v| v * v).sum();
    let t = if long > 0.0 { ((0..3).map(|k| (p[k] - a[k]) * d[k]).sum::<f64>() / long).clamp(0.0, 1.0) } else { 0.0 };
    (0..3).map(|k| (p[k] - a[k] - d[k] * t).powi(2)).sum::<f64>().sqrt()
}

/// Those of `new` that do not lie along `old`'s: neither one of them, either way round to the hundredth of a millimetre, nor
/// one cut elsewhere, as an even slope's lines are when its planes are merged another way.
fn fresh(old: &[[P3; 2]], new: Vec<[P3; 2]>) -> Vec<[P3; 2]> {
    let key = |[a, b]: &[P3; 2]| {
        let (a, b) = (a.map(|v| (v * 100.0).round() as i64), b.map(|v| (v * 100.0).round() as i64));
        if a <= b { (a, b) } else { (b, a) }
    };
    let have: HashSet<_> = old.iter().map(key).collect();
    let mut left: Vec<[P3; 2]> = new.iter().filter(|e| !have.contains(&key(e))).copied().collect();
    let now: HashSet<_> = new.iter().map(key).collect();
    let gone: Vec<&[P3; 2]> = old.iter().filter(|e| !now.contains(&key(e))).collect();
    // An edit leaves few of either: past that many, all of them count as changed.
    if left.len().saturating_mul(gone.len()) <= 1_000_000 {
        left.retain(|e| {
            let middle = [0, 1, 2].map(|k| (e[0][k] + e[1][k]) / 2.0);
            ![e[0], middle, e[1]].into_iter().all(|p| gone.iter().any(|g| off(p, g) <= 0.05))
        });
    }
    left
}

/// A ground round the points moved: as it is and as held, and those of its triangles that differ between the two, with the ones
/// beside them. These are the whole ground's own; the rest of the patch may be only its own, along the cut.
struct Patch {
    was: Floor,
    held: Floor,
    differ: Vec<[P2; 3]>,
}

/// A box in plan: its south-west and north-east.
type Box2 = (P2, P2);

fn inside((lo, hi): Box2, p: P2, by: f64) -> bool {
    p.0 > lo.0 + by && p.1 > lo.1 + by && p.0 < hi.0 - by && p.1 < hi.1 - by
}

fn boxed<'a>(points: impl IntoIterator<Item = &'a P2>) -> Box2 {
    points.into_iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), p| {
        (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))
    })
}

/// `was` and `held`, cut down to a patch round the points that differ, whose triangles there are the whole shapes': none for a
/// small shape, one changed in many places, or where no patch well under the whole will do.
fn around(was: &Floor, held: &Floor) -> Option<Patch> {
    let (old, new) = (&was.shape.points, &held.shape.points);
    // A slope runs from the outline, which a patch hasn't.
    if new.len() < FEWEST || held.slope != 0.0 || was.boundary != held.boundary || was.openings != held.openings {
        return None;
    }
    // The points in their order, but for those changed: one given to a corner by the drag comes last.
    if new.len() < old.len() || new.len() - old.len() > MOST_MOVED {
        return None;
    }
    let mut moved: Vec<P2> = Vec::new();
    for (a, b) in old.iter().zip(new) {
        if a.at != b.at || a.z != b.z {
            moved.extend([a.at, b.at]);
            if moved.len() > 2 * MOST_MOVED {
                return None;
            }
        }
    }
    moved.extend(new.iter().skip(old.len()).map(|p| p.at));
    if moved.is_empty() || moved.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let all = boxed(held.boundary.iter().chain(new.iter().map(|p| &p.at)));
    let apart = ((all.1.0 - all.0.0) * (all.1.1 - all.0.1) / new.len() as f64).sqrt();
    let middle = boxed(&moved);
    let mut pad = 6.5 * apart;
    for _ in 0..5 {
        if !(pad.is_finite() && pad > 10.0 * TOL) {
            return None;
        }
        // On the whole's own grid: what is rounded to it falls the same way.
        let whole = |v: f64, from: f64| from + ((v - from) / 10.0).round() * 10.0;
        let round = |p: P2| P2(whole(p.0, all.0.0), whole(p.1, all.0.1));
        let cut = (round(P2(middle.0.0 - pad, middle.0.1 - pad)), round(P2(middle.1.0 + pad, middle.1.1 + pad)));
        let wide = (cut.1.0 - cut.0.0) * (cut.1.1 - cut.0.1);
        if wide > (all.1.0 - all.0.0) * (all.1.1 - all.0.1) / 4.0 {
            return None;
        }
        if let Some(found) = patch(was, held, &moved, cut) {
            return Some(found);
        }
        pad *= 2.0;
    }
    None
}

/// [`around`] within `cut`: none where a triangle that differs may not be the whole's.
fn patch(was: &Floor, held: &Floor, moved: &[P2], cut: Box2) -> Option<Patch> {
    let (lo, hi) = cut;
    let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
    // The outline within the box: the box itself, or what one run of the outline leaves of it.
    let crossed = |ring: &[P2]| geom::ring_edges(ring).filter(|(a, b)| within(cut, *a, *b).is_some()).count();
    let boundary = if crossed(&held.boundary) == 0 {
        if !geom::contains(&held.boundary, P2((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0)) {
            return None;
        }
        corners.to_vec()
    } else {
        // Once in and once out: an outline that comes back would be cut in parts.
        let ins =
            geom::ring_edges(&held.boundary).filter_map(|(a, b)| within(cut, a, b).map(|(p, q)| (p != a) as usize + (q != b) as usize));
        if ins.sum::<usize>() != 2 {
            return None;
        }
        let sides: [&dyn Fn(P2) -> f64; 4] = [&|p| p.0 - lo.0, &|p| p.1 - lo.1, &|p| hi.0 - p.0, &|p| hi.1 - p.1];
        sides.iter().fold(held.boundary.clone(), |ring, side| geom::clip(&ring, side))
    };
    if boundary.len() < 3 {
        return None;
    }
    let mut openings = Vec::new();
    for hole in &held.openings {
        if hole.iter().all(|p| inside(cut, *p, 10.0 * TOL)) {
            openings.push(hole.clone());
        } else if crossed(hole) > 0 || geom::contains(hole, lo) {
            return None;
        }
    }
    // The corners the cut made are none of the whole's.
    let mut made: Vec<P2> =
        boundary.iter().filter(|p| !(inside(cut, **p, TOL) && held.boundary.iter().any(|q| q.dist(**p) <= TOL))).copied().collect();
    let mut cut_down = |f: &Floor| -> Shape {
        let points: Vec<ShapePoint> = f.shape.points.iter().filter(|p| inside(cut, p.at, 2.0 * TOL)).cloned().collect();
        let mut lines = Vec::new();
        for l in &f.shape.lines {
            let Some((a, b)) = within(cut, l.a, l.b) else { continue };
            made.extend([(a, l.a), (b, l.b)].into_iter().filter(|(p, end)| p != end).map(|(p, _)| p));
            if a.dist(b) > TOL {
                lines.push(SplitLine { a, b, ..l.clone() });
            }
        }
        Shape { points, lines }
    };
    let (mut old, mut new) = (cut_down(was), cut_down(held));
    // The cut's corners stand as high as the ground near them, the same in both, so no cliff of contours runs round it.
    let still = |p: &&ShapePoint| !moved.iter().any(|q| q.dist(p.at) <= TOL);
    let near = |at: P2| old.points.iter().filter(still).min_by(|a, b| a.at.dist(at).total_cmp(&b.at.dist(at))).map(|p| p.z);
    let rims: Vec<ShapePoint> = made.iter().filter_map(|&at| Some(ShapePoint { at, z: near(at)?, ..Default::default() })).collect();
    if rims.len() != made.len() {
        return None;
    }
    old.points.extend(rims.iter().cloned());
    new.points.extend(rims);

    // Each triangle that differs, and each beside one, is a triangle of the whole: between corners of its own, and round no
    // other point of it.
    let drawn = |s: &Shape| -> Option<Vec<[P2; 3]>> {
        let points: Vec<P2> = s.points.iter().map(|p| p.at).collect();
        let lines: Vec<(P2, P2)> = s.lines.iter().map(|l| (l.a, l.b)).collect();
        let t = crate::triangulation::constrained(&boundary, &openings, &points, &lines).ok()?;
        t.triangles.iter().map(|k| Some([*t.points.get(k[0])?, *t.points.get(k[1])?, *t.points.get(k[2])?])).collect()
    };
    let (before, after) = (drawn(&old)?, drawn(&new)?);
    let bits = |t: &[P2; 3]| {
        let mut keys = t.map(|p| (p.0.to_bits(), p.1.to_bits()));
        keys.sort_unstable();
        keys
    };
    let had: HashSet<_> = before.iter().map(bits).collect();
    let has: HashSet<_> = after.iter().map(bits).collect();
    let at_moved = |t: &[P2; 3]| t.iter().any(|p| moved.iter().any(|q| q.dist(*p) <= TOL));
    let (mut far, mut differ) = (Vec::new(), Vec::new());
    for (tris, others) in [(&before, &has), (&after, &had)] {
        let differs = |t: &[P2; 3]| at_moved(t) || !others.contains(&bits(t));
        let at: HashSet<(u64, u64)> = tris.iter().filter(|t| differs(t)).flat_map(bits).collect();
        for t in tris.iter().filter(|t| bits(t).iter().filter(|c| at.contains(c)).count() >= 2) {
            if t.iter().any(|p| made.iter().any(|q| q.dist(*p) <= TOL)) {
                return None;
            }
            differ.push(*t);
            let (c, r) = round(t)?;
            let slack = r * 1e-9 + 2.0 * TOL;
            if !(c.0 - r > lo.0 + slack && c.1 - r > lo.1 + slack && c.0 + r < hi.0 - slack && c.1 + r < hi.1 - slack) {
                far.push((c, r + slack));
            }
        }
    }
    if !far.is_empty() {
        // Past the outline a circle may reach as far as it likes, where no point is.
        let reach = far
            .iter()
            .fold((lo, hi), |(lo, hi), (c, r)| (P2(lo.0.min(c.0 - r), lo.1.min(c.1 - r)), P2(hi.0.max(c.0 + r), hi.1.max(c.1 + r))));
        let ends = held.shape.lines.iter().flat_map(|l| [&l.a, &l.b]);
        let rings = held.boundary.iter().chain(held.openings.iter().flatten());
        let mut others = held.shape.points.iter().map(|p| &p.at).chain(ends).chain(rings);
        if others.any(|p| !inside(cut, *p, 2.0 * TOL) && inside(reach, *p, 0.0) && far.iter().any(|(c, r)| c.dist(*p) < *r)) {
            return None;
        }
    }
    let of = |shape: Shape| Floor { shape, boundary: boundary.clone(), openings: openings.clone(), ..held.clone() };
    Some(Patch { was: of(old), held: of(new), differ })
}

/// The part of a–b in box `cut`; an end within it stays the end it is.
fn within((lo, hi): Box2, a: P2, b: P2) -> Option<(P2, P2)> {
    let (mut from, mut to) = (0.0f64, 1.0f64);
    let d = b - a;
    for (p, q) in [(-d.0, a.0 - lo.0), (d.0, hi.0 - a.0), (-d.1, a.1 - lo.1), (d.1, hi.1 - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            from = from.max(q / p);
        } else {
            to = to.min(q / p);
        }
    }
    (from <= to).then(|| (if from > 0.0 { a + d * from } else { a }, if to < 1.0 { a + d * to } else { b }))
}

/// The circle through a triangle's corners: its middle and how far they are from it.
fn round([a, b, c]: &[P2; 3]) -> Option<(P2, f64)> {
    let (b, c) = (*b - *a, *c - *a);
    let d = 2.0 * (b.0 * c.1 - b.1 * c.0);
    let (bb, cc) = (b.0 * b.0 + b.1 * b.1, c.0 * c.0 + c.1 * c.1);
    let to = P2((c.1 * bb - b.1 * cc) / d, (b.0 * cc - c.0 * bb) / d);
    to.is_finite().then(|| (*a + to, to.0.hypot(to.1)))
}
