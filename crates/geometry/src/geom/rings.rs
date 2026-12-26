//! What a closed ring of points measures and holds.

use super::*;

/// The edges of a closed ring: (p0, p1), (p1, p2) … (pn, p0).
pub fn ring_edges(ring: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    ring.iter().copied().zip(ring.iter().copied().cycle().skip(1))
}

/// Signed area of a ring (counter-clockwise positive).
pub fn area(ring: &[P2]) -> f64 {
    let Some((&origin, rest)) = ring.split_first() else { return 0.0 };
    // Preserve the usual winding and tie breaks of projected edges near
    // the origin. Shift to a corner when rounding a coordinate product
    // can lose even a 0.01 mm square.
    let distance = origin.0.abs().max(origin.1.abs());
    if distance * distance * f64::EPSILON < 0.01 * 0.01 {
        return ring_edges(ring).map(|(a, b)| a.cross(b)).sum::<f64>() / 2.0;
    }
    rest.windows(2).map(|edge| (edge[0] - origin).cross(edge[1] - origin)).sum::<f64>() / 2.0
}

/// The centre of a ring's area; its corners' average when it has none.
pub fn centroid(ring: &[P2]) -> P2 {
    let a = area(ring);
    if a.abs() < 1e-9 {
        let n = ring.len().max(1) as f64;
        return P2(ring.iter().map(|p| p.0).sum::<f64>() / n, ring.iter().map(|p| p.1).sum::<f64>() / n);
    }
    // About the first corner, so far-off coordinates keep their precision.
    let o = ring.first().copied().unwrap_or_default();
    let (x, y) = ring_edges(ring).fold((0.0, 0.0), |(x, y), (p, q)| {
        let (p, q) = (p - o, q - o);
        let c = p.cross(q);
        (x + (p.0 + q.0) * c, y + (p.1 + q.1) * c)
    });
    P2(o.0 + x / (6.0 * a), o.1 + y / (6.0 * a))
}

pub fn perimeter(ring: &[P2]) -> f64 {
    ring_edges(ring).map(|(a, b)| a.dist(b)).sum()
}

/// Even-odd point in ring.
pub fn contains(ring: &[P2], p: P2) -> bool {
    // `(a.1 > p.1) != (b.1 > p.1)` rules out a horizontal edge, so the division is safe.
    ring_edges(ring).filter(|(a, b)| (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1)).count() % 2 == 1
}

/// A ring's corners: its points less those on a straight run between their neighbours.
pub fn corners(ring: &[P2]) -> Vec<P2> {
    let n = ring.len();
    let pt = |i: usize| ring.get(i % n.max(1)).copied().unwrap_or_default();
    (0..n)
        .map(|i| (pt(i + n - 1), pt(i), pt(i + 1)))
        .filter(|(a, b, c)| (*b - *a).unit().cross((*c - *b).unit()).abs() > 1e-6)
        .map(|(_, b, _)| b)
        .collect()
}

/// A ring's box, `[x0, y0, x1, y1]`, grown by `grow`; an empty ring's holds nothing, one not finite everything.
pub fn ring_box(ring: &[P2], grow: f64) -> [f64; 4] {
    let b = ring.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| {
        [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
    });
    if ring.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return [f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY];
    }
    [b[0] - grow, b[1] - grow, b[2] + grow, b[3] + grow]
}
