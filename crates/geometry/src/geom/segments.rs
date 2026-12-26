//! A segment or a line against a point or another one.

use super::*;

/// Where the ray from `p` along `dir` first meets one of `edges`, past `p`: none when it meets none.
pub fn ray_hit(p: P2, dir: P2, edges: impl Iterator<Item = (P2, P2)>) -> Option<P2> {
    edges
        .filter_map(|(a, b)| {
            let e = b - a;
            let den = dir.cross(e);
            if den.abs() < 1e-12 {
                return None;
            }
            // p + dir t = a + e u
            let t = (a - p).cross(e) / den;
            let u = (a - p).cross(dir) / den;
            (t > 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&u)).then_some(t)
        })
        .min_by(f64::total_cmp)
        .map(|t| p + dir * t)
}

/// Whether the line through `a` and `b` runs the way the one through `c` and `d` does, within a
/// thousandth of a radian.
pub fn parallel(a: P2, b: P2, c: P2, d: P2) -> bool {
    (b - a).unit().cross((d - c).unit()).abs() <= 1e-3
}

/// The interpolated depth at a pixel covered by a projected triangle.
pub fn depth_at([a, b, c]: [(f64, f64, f64); 3], (x, y): (f64, f64)) -> Option<f64> {
    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if !area.is_finite() || area.abs() <= 1e-12 {
        return None;
    }
    let wa = ((b.0 - x) * (c.1 - y) - (b.1 - y) * (c.0 - x)) / area;
    let wb = ((c.0 - x) * (a.1 - y) - (c.1 - y) * (a.0 - x)) / area;
    let wc = 1.0 - wa - wb;
    let z = wa * a.2 + wb * b.2 + wc * c.2;
    (wa >= -1e-9 && wb >= -1e-9 && wc >= -1e-9 && z.is_finite()).then_some(z)
}

/// How far along `a`→`b` the point nearest `p` lies, from 0 at `a` to 1 at `b`.
pub fn param_on_segment(p: P2, a: P2, b: P2) -> f64 {
    let d = b - a;
    let len2 = d.dot(d);
    if len2 > 0.0 { ((p - a).dot(d) / len2).clamp(0.0, 1.0) } else { 0.0 }
}

pub fn dist_to_segment(p: P2, a: P2, b: P2) -> f64 {
    p.dist(a + (b - a) * param_on_segment(p, a, b))
}

/// Where the line through `a` and `b` meets the line through `c` and `d`; `None` when they're
/// parallel.
pub fn line_intersection(a: P2, b: P2, c: P2, d: P2) -> Option<P2> {
    let (r, s) = (b - a, d - c);
    let den = r.cross(s);
    if den.abs() <= 1e-12 * r.length() * s.length() {
        return None;
    }
    Some(a + r * ((c - a).cross(s) / den))
}

/// Where `a`→`b` properly crosses `c`→`d`, as a parameter along `a`→`b` strictly inside (0, 1).
pub fn crossing(a: P2, b: P2, c: P2, d: P2) -> Option<f64> {
    let (r, s) = (b - a, d - c);
    let den = r.cross(s);
    if den.abs() <= 1e-12 * r.length() * s.length() {
        return None; // parallel
    }
    let t = (c - a).cross(s) / den;
    let u = (c - a).cross(r) / den;
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then_some(t)
}

/// `p` to the micron: what a point meant to be exact is, without float noise.
pub fn micron(p: P2) -> P2 {
    P2((p.0 * 1e3).round() / 1e3, (p.1 * 1e3).round() / 1e3)
}
