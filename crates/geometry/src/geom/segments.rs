//! Depth and strict crossings for the drawing and model crates.

use super::P2;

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
