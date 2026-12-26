//! Preserve editable polygon edges when a hole opens onto its outer contour
//! and when two moving sides sometimes leave no area between them.
use super::{Builder, Outline, Result, Ring, algebra, flow, number};

type Point = [String; 2];

/// A rectangle in either winding. All equal coordinates must have identical formulas.
fn rectangle((points, turns): &Ring) -> Option<&[Point]> {
    let [a, b, c, d, end] = points.as_slice() else { return None };
    if !turns.is_empty() || a != end || a[0] == c[0] || a[1] == c[1] {
        return None;
    }
    let axis = |k: usize| a[k] == b[k] && b[1 - k] == c[1 - k] && c[k] == d[k] && d[1 - k] == a[1 - k];
    (axis(0) || axis(1)).then_some(&points[..4])
}

impl Outline {
    /// A face with no width or no height cannot paint or mask. Its original
    /// contour remains available to the separate stroke pass.
    pub(super) fn fill_rings(&self) -> impl Iterator<Item = &[Point]> {
        self.rings.iter().filter_map(|(points, turns)| {
            let (_, ring) = points.split_last()?;
            if ring.len() < 3 || turns.is_empty() && [0, 1].iter().any(|&axis| ring.iter().all(|p| p[axis] == ring[0][axis])) {
                return None;
            }
            Some(ring)
        })
    }

    /// When both parallel sides of a prism move, they can coincide at just one
    /// setting. Keep the form and all its expressions, including its original
    /// visibility, and draw it again as soon as the sides separate.
    pub(super) fn moving_edges(&self, b: &Builder, notched: bool) -> Result<Option<String>> {
        if !self.circles.is_empty() || self.rings.len() > 1 && !notched {
            return Ok(None);
        }
        let Some(points) = self.rings.first().and_then(rectangle) else { return Ok(None) };
        let mut guard = None;
        for (a, c) in points[0].iter().zip(&points[2]) {
            if number(a).is_err() && number(c).is_err() && algebra::together(a, -1., c).is_none() {
                let translated = super::array::stationary_span(b, a, c);
                let (a, c) = translated.as_ref().map_or((a, c), |(u, v)| (u, v));
                if algebra::together(a, -1., c).is_some_and(|span| span != 0.) {
                    continue;
                }
                let a = b.shared.keep(a.clone())?;
                let c = b.shared.keep(c.clone())?;
                let separate = b.shared.named(format!("abs(({a})-({c}))>0"), 0)?;
                b.shared.span_checks.borrow_mut().insert(separate.clone());
                guard = flow::guard(&b.shared, if guard.is_some() { &guard } else { &b.guard }, &separate)?;
            }
        }
        Ok(guard)
    }

    /// A rectangular inset sharing an outer edge is a notch. Splice only when
    /// both ends and the depth are strictly inside the same edge spans for all
    /// inputs. Independent, crossing and merely adjacent rings stay untouched.
    pub(super) fn notch(&self) -> Option<Vec<Point>> {
        let [outer, inner] = self.rings.as_slice() else { return None };
        if !self.circles.is_empty() {
            return None;
        }
        let (outer, inner) = (rectangle(outer)?, rectangle(inner)?);
        for i in 0usize..4 {
            let [a, b, c, d] = [0usize, 1, 2, 3].map(|n| &outer[(i + n) % 4]);
            let fixed = usize::from(a[0] != b[0]);
            let along = 1 - fixed;
            for j in 0usize..4 {
                let [p, q, r, s] = [0usize, 1, 2, 3].map(|n| &inner[(j + n) % 4]);
                if p[fixed] != a[fixed] || q[fixed] != a[fixed] {
                    continue;
                }
                algebra::fraction(&a[fixed], &d[fixed], &r[fixed])?;
                let position = |point: &Point| algebra::fraction(&a[along], &b[along], &point[along]);
                let (u, v) = (position(p)?, position(q)?);
                if u == v {
                    return None;
                }
                let route = if u < v { [a, p, s, r, q, b, c, d] } else { [a, q, r, s, p, b, c, d] };
                return Some(route.into_iter().cloned().collect());
            }
        }
        None
    }
}
