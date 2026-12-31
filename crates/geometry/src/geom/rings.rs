//! What a closed ring of points measures and holds.

use super::*;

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
