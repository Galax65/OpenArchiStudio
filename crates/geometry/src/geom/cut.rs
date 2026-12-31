//! Rings cut: hulls, triangles, one ring less another, a footprint in convex pieces.

use super::*;

/// A counter-clockwise ring grown outward by `d`: each edge moved out, the corners where they meet.
pub fn grow(ring: &[P2], d: f64) -> Vec<P2> {
    let n = ring.len();
    let pt = |i: usize| ring.get(i % n.max(1)).copied().unwrap_or_default();
    // An edge moved out: to its right, going counter-clockwise.
    let out = |a: P2, b: P2| {
        let shift = (b - a).unit().perp() * -d;
        (a + shift, b + shift)
    };
    (0..n)
        .map(|i| {
            let ((a, b), (c, e)) = (out(pt(i + n - 1), pt(i)), out(pt(i), pt(i + 1)));
            line_intersection(a, b, c, e).unwrap_or(b)
        })
        .collect()
}

/// The convex hull round `points`, counter-clockwise (Andrew's monotone chain).
pub fn hull(mut points: Vec<P2>) -> Vec<P2> {
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup_by(|a, b| a.dist(*b) < 1e-9);
    if points.len() < 3 {
        return points;
    }
    let mut out: Vec<P2> = Vec::with_capacity(points.len() + 1);
    for pass in [false, true] {
        let start = out.len();
        let chain: Box<dyn Iterator<Item = &P2>> = if pass { Box::new(points.iter().rev()) } else { Box::new(points.iter()) };
        for &p in chain {
            while out.len() >= start + 2 && out.get(out.len() - 2).zip(out.last()).is_some_and(|(a, b)| (*b - *a).cross(p - *a) <= 0.0) {
                out.pop();
            }
            out.push(p);
        }
        // Each chain's last point starts the other.
        out.pop();
    }
    out
}

/// A simple ring cut into triangles, as indices into it, each counter-clockwise: ear clipping.
/// A ring that crosses itself gets the ears there are; a point repeated in a row is one corner.
pub fn triangulate(ring: &[P2]) -> Vec<[usize; 3]> {
    let pt = |i: usize| ring.get(i).copied().unwrap_or_default();
    let mut left: Vec<usize> = (0..ring.len()).collect();
    left.dedup_by(|b, a| pt(*a).dist(pt(*b)) < 1e-6);
    if left.len() > 1 && left.first().zip(left.last()).is_some_and(|(a, b)| pt(*a).dist(pt(*b)) < 1e-6) {
        left.pop();
    }
    if area(ring) < 0.0 {
        left.reverse();
    }
    // Whether `p` is in the counter-clockwise triangle `a`, `b`, `c`, or on its edge.
    let inside = |p: P2, a: P2, b: P2, c: P2| (b - a).cross(p - a) >= 0.0 && (c - b).cross(p - b) >= 0.0 && (a - c).cross(p - c) >= 0.0;
    let mut out = Vec::new();
    // ponytail: O(n³) ear clipping, fine for floor outlines; a sweep if outlines grow to thousands of points.
    while left.len() >= 3 {
        let n = left.len();
        let corner = |k: usize| (left[(k + n - 1) % n], left[k], left[(k + 1) % n]);
        let ear = (0..n).find(|&k| {
            let (a, b, c) = corner(k);
            (pt(b) - pt(a)).cross(pt(c) - pt(b)) > 0.0
                && left.iter().all(|&j| j == a || j == b || j == c || !inside(pt(j), pt(a), pt(b), pt(c)))
        });
        let Some(k) = ear else { break };
        let (a, b, c) = corner(k);
        out.push([a, b, c]);
        left.remove(k);
    }
    out
}

/// The part of a ring where `f` is zero or more, side by side (Sutherland-Hodgman): exact for an
/// `f` that's linear, which cuts it along a line.
pub fn clip(ring: &[P2], f: impl Fn(P2) -> f64) -> Vec<P2> {
    let mut kept = Vec::with_capacity(ring.len() + 2);
    for (a, b) in ring_edges(ring) {
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            kept.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            kept.push(a + (b - a) * (fa / (fa - fb)));
        }
    }
    kept
}

/// The half-planes of a convex ring, as (point, edge) pairs for which the ring lies to the left, whichever way round it was given.
fn convex_sides(hole: &[P2]) -> Vec<(P2, P2)> {
    let turned: Vec<P2>;
    let hole = if area(hole) < 0.0 {
        turned = hole.iter().rev().copied().collect();
        &turned
    } else {
        hole
    };
    ring_edges(hole).filter(|(a, b)| a.dist(*b) > 0.0).map(|(a, b)| (a, b - a)).collect()
}

/// `ring` less the convex ring `hole`, as convex pieces if `ring` is, side by side (each clipped to outside one of the hole's edges
/// and inside those before it): none when the hole covers it, itself when the hole misses it.
pub fn subtract_convex(ring: &[P2], hole: &[P2]) -> Vec<Vec<P2>> {
    partition_convex(ring, hole).0
}

/// Disjoint outside parts and the common part, with shared intersections.
pub fn partition_convex(ring: &[P2], hole: &[P2]) -> (Vec<Vec<P2>>, Option<Vec<P2>>) {
    let sides = convex_sides(hole);
    if sides.is_empty() {
        return (vec![ring.to_vec()], None);
    }
    let mut pieces = Vec::new();
    // What lies inside the sides before this one, narrowing as the sides go.
    let mut inside = ring.to_vec();
    for (a, d) in &sides {
        let left = |q: P2| d.cross(q - *a);
        let out = clip(&inside, |q| -left(q));
        if out.len() >= 3 && area(&out).abs() > 0.0 {
            pieces.push(out);
        }
        inside = clip(&inside, left);
        if inside.len() < 3 {
            break;
        }
    }
    // A hole that misses the ring cut nothing out of it: the first side took it all as outside, or the pieces are the ring in two.
    if inside.len() < 3 || area(&inside).abs() <= 0.0 {
        return (vec![ring.to_vec()], None);
    }
    (pieces, Some(inside))
}

/// The parts of the polyline `line` outside the convex ring `hole`, each a polyline: a line the hole cuts is two, one it
/// misses is itself, one inside it is none.
pub fn line_outside_convex(line: &[P2], hole: &[P2]) -> Vec<Vec<P2>> {
    let sides = convex_sides(hole);
    let mut out: Vec<Vec<P2>> = Vec::new();
    let mut now: Vec<P2> = Vec::new();
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        // The stretch of a→b inside the hole, as fractions of its length: where it is on the left of every side.
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for (p, d) in &sides {
            let (fa, fb) = (d.cross(a - *p), d.cross(b - *p));
            if fa < 0.0 && fb < 0.0 {
                (t0, t1) = (1.0, 0.0);
                break;
            }
            if fa < 0.0 {
                t0 = t0.max(fa / (fa - fb));
            } else if fb < 0.0 {
                t1 = t1.min(fa / (fa - fb));
            }
        }
        let missed = t0 >= t1;
        let push = |now: &mut Vec<P2>, q: P2| {
            if now.last() != Some(&q) {
                now.push(q);
            }
        };
        if missed {
            push(&mut now, a);
            push(&mut now, b);
            continue;
        }
        if t0 > 0.0 {
            push(&mut now, a);
            push(&mut now, a + (b - a) * t0);
        }
        if now.len() >= 2 {
            out.push(std::mem::take(&mut now));
        }
        now.clear();
        if t1 < 1.0 {
            push(&mut now, a + (b - a) * t1);
            push(&mut now, b);
        }
    }
    if now.len() >= 2 {
        out.push(now);
    }
    out
}

/// The most pieces [`split_holes`] makes of one footprint.
pub const MAX_PIECES: usize = 64;

/// One of the pieces a footprint with courtyards is cut into: a convex ring, counter-clockwise, and its edges (numbered from its first
/// point, edge `i` running to point `i + 1`) that the cut made, which lie along no edge of the footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub ring: Vec<P2>,
    pub cut: Vec<usize>,
}

/// A footprint with courtyards cut into convex pieces that leave the courtyards open, or none where it cannot be: a ring that is not
/// simple, a courtyard that is not inside it or crosses another, more pieces than [`MAX_PIECES`], or anything not finite. The footprint is
/// cut along the vertical through each of its corners, which leaves trapezoids, and trapezoids that make a convex piece together are
/// joined. The pieces fill exactly the area of the footprint less its courtyards, which is checked.
pub fn split_holes(outer: &[P2], holes: &[Vec<P2>]) -> Option<Vec<Piece>> {
    const EPS: f64 = 1e-6;
    // Corners closer across than this are on one vertical (a footprint turned a hair off the grid has corners a thousandth of a
    // millimetre apart, and a strip that thin is no piece); a strip loses at most this much of the area, which the check allows.
    const STRIP: f64 = 0.5;
    let rings: Vec<&[P2]> = std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)).collect();
    if rings.iter().any(|r| r.len() < 3 || r.iter().any(|p| !p.is_finite() || p.0.abs() > 1e9 || p.1.abs() > 1e9)) {
        return None;
    }
    let edges: Vec<(P2, P2)> = rings.iter().flat_map(|r| ring_edges(r)).collect();
    let want = area(outer).abs() - holes.iter().map(|h| area(h).abs()).sum::<f64>();
    if want.is_nan() || want <= 0.0 {
        return None;
    }
    let mut xs: Vec<f64> = edges.iter().flat_map(|(a, b)| [a.0, b.0]).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < STRIP);
    // Between two verticals, the edges that cross the strip whole, in order from the bottom: they pair up (inside, outside, ...).
    let y_at = |(a, b): (P2, P2), x: f64| a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0);
    let mut pieces: Vec<Vec<P2>> = Vec::new();
    for w in xs.windows(2) {
        let (x0, x1) = (w[0], w[1]);
        let xm = (x0 + x1) / 2.0;
        let mut across: Vec<(P2, P2)> = edges
            .iter()
            .copied()
            .filter(|(a, b)| (b.0 - a.0).abs() > STRIP && a.0.min(b.0) <= x0 + STRIP && a.0.max(b.0) >= x1 - STRIP)
            .collect();
        across.sort_by(|a, b| y_at(*a, xm).total_cmp(&y_at(*b, xm)));
        if across.len() % 2 == 1 {
            return None;
        }
        for pair in across.as_chunks::<2>().0 {
            let (lo, hi) = (pair[0], pair[1]);
            let mut ring = vec![P2(x0, y_at(lo, x0)), P2(x1, y_at(lo, x1)), P2(x1, y_at(hi, x1)), P2(x0, y_at(hi, x0))];
            ring.dedup_by(|a, b| a.dist(*b) < EPS);
            if ring.len() > 1 && ring[0].dist(ring[ring.len() - 1]) < EPS {
                ring.pop();
            }
            if ring.len() >= 3 && area(&ring) > 100.0 {
                pieces.push(ring);
            }
            if pieces.len() > 20 * MAX_PIECES {
                return None;
            }
        }
    }
    // Joined where two share a whole edge and the result is still convex.
    let convex = |r: &[P2]| {
        let n = r.len();
        (0..n).all(|i| (r[(i + 1) % n] - r[i]).cross(r[(i + 2) % n] - r[(i + 1) % n]) >= -EPS)
    };
    // `a` and `b` joined along the edge they share, if they share a whole one and the result is convex.
    let join = |a: &[P2], b: &[P2]| -> Option<Vec<P2>> {
        for (ai, (_, q)) in ring_edges(a).enumerate() {
            let p = a[ai];
            let Some(bi) = ring_edges(b).position(|(u, v)| u.dist(q) < EPS && v.dist(p) < EPS) else { continue };
            // a runs p -> q along the shared edge, b runs q -> p: round a from q back to p, then round b from p on to q.
            let (na, nb) = (a.len(), b.len());
            let mut ring: Vec<P2> = (0..na).map(|k| a[(ai + 1 + k) % na]).collect();
            ring.extend((2..nb).map(|k| b[(bi + k) % nb]));
            ring.dedup_by(|x, y| x.dist(*y) < EPS);
            let n = ring.len();
            let kept: Vec<P2> = (0..n)
                .filter(|k| (ring[*k] - ring[(k + n - 1) % n]).cross(ring[(k + 1) % n] - ring[*k]).abs() > EPS * 1e-3)
                .map(|k| ring[k])
                .collect();
            if kept.len() >= 3 && convex(&kept) && (area(&kept) - area(a) - area(b)).abs() <= 1e-6 * area(&kept).abs().max(1.0) {
                return Some(kept);
            }
        }
        None
    };
    loop {
        let mut found = None;
        'search: for i in 0..pieces.len() {
            for j in i + 1..pieces.len() {
                if let Some(joined) = join(&pieces[i], &pieces[j]) {
                    found = Some((i, j, joined));
                    break 'search;
                }
            }
        }
        let Some((i, j, joined)) = found else { break };
        pieces[i] = joined;
        pieces.remove(j);
    }
    if pieces.is_empty() || pieces.len() > MAX_PIECES {
        return None;
    }
    let got: f64 = pieces.iter().map(|r| area(r)).sum();
    if (got - want).abs() > 1e-3 * want.max(1.0) {
        return None;
    }
    // The edges of a piece that lie along no edge of the footprint were made by the cut.
    let on_edge = |a: P2, b: P2| edges.iter().any(|(u, v)| dist_to_segment(a, *u, *v) < 1e-3 && dist_to_segment(b, *u, *v) < 1e-3);
    Some(
        pieces
            .into_iter()
            .map(|ring| {
                let cut = ring_edges(&ring).enumerate().filter(|(_, (a, b))| !on_edge(*a, *b)).map(|(i, _)| i).collect();
                Piece { ring, cut }
            })
            .collect(),
    )
}
