//! Straight triangles and squares obtained by applying one common scale
//! to a fixed template. The scale may change sign across variants.
use super::*;

/// A joined array can still hold an if after its row count is known.
/// Specialise just the decided arm, never an input's current value.
pub(super) fn arm(b: &mut Builder, mut text: String) -> Result<String> {
    for _ in 0..16 {
        b.step()?;
        let source = b.shared.formula(&text).unwrap_or(text);
        let Some(list) = source.strip_prefix("if").and_then(algebra::inner) else { return Ok(source) };
        let args = arguments(list)?;
        let [test, yes, no] = args.as_slice() else { return Err("invalid polygon coordinate".into()) };
        let Some(x) = cases::settled(&b.shared, &b.guard, test) else { return Ok(source) };
        text = reckon::known(b, if x == 0. { no } else { yes });
    }
    Err("polygon coordinate nesting limit".into())
}

struct Scaled<const N: usize> {
    q: [[f64; 2]; N],
    scale: String,
    twice_area: f64,
}

impl<const N: usize> Scaled<N> {
    fn read(points: &[Position]) -> Result<Self> {
        if points.len() != N {
            return Err("invalid polygon vertex count".into());
        }
        let literal = points.iter().flatten().all(|v| numeric(v).is_some());
        let mut common = None;
        let mut q = [[0.; 2]; N];
        for (row, point) in q.iter_mut().zip(points) {
            for (slot, text) in row.iter_mut().zip(point) {
                if let Some(x) = numeric(text) {
                    if !literal && x != 0. {
                        return Err("independent triangle coordinates".into());
                    }
                    *slot = x;
                    continue;
                }
                if text.starts_with('"') || text.parse::<f64>().is_ok() {
                    return Err("invalid polygon coordinate".into());
                }
                let (factor, coefficient) = match algebra::sides(text) {
                    Some((a, "*", c)) if numeric(c).is_some() => (a, number(c)?),
                    Some((a, "*", c)) if numeric(a).is_some() => (c, number(a)?),
                    _ => (text.as_str(), 1.),
                };
                if coefficient == 0. {
                    continue;
                }
                if common.replace(factor).is_some_and(|prior| prior != factor) {
                    return Err("independent triangle coordinates".into());
                }
                *slot = coefficient;
            }
        }
        let (a, c, e) = (q[0], q[1], q[2]);
        let left = (c[0] - a[0]) * (e[1] - a[1]);
        let right = (c[1] - a[1]) * (e[0] - a[0]);
        let twice_area = left - right;
        // Ambiguous orientation is a refusal, never a snap to a neighbouring line.
        if !twice_area.is_normal() || twice_area.abs() <= 8. * f64::EPSILON * (left.abs() + right.abs()) {
            return Err("degenerate polygon triangle".into());
        }
        let shape = Self { q, scale: common.unwrap_or("1").into(), twice_area };
        if N == 4 {
            shape.square()?;
        }
        Ok(shape)
    }

    fn sign(&self, b: &Builder) -> Option<f64> {
        if let Some(x) = numeric(&self.scale) {
            return Some(x.signum());
        }
        let proved = |op: &str| cases::settled(&b.shared, &b.guard, &format!("({}){op}(0)", self.scale)) == Some(1.);
        if proved(">") {
            Some(1.)
        } else if proved("<") {
            Some(-1.)
        } else {
            None
        }
    }

    /// The two signs are related by a half turn. At zero the contour vanishes.
    /// On a loop retry we may add a new suffix under a visibility guard;
    /// no ordinary translation may assume this condition.
    fn nonzero(&self, b: &mut Builder) -> Result<()> {
        if self.sign(b).is_some() {
            return Ok(());
        }
        let condition = b.shared.keep(format!("(abs({}))>(0)", self.scale))?;
        match cases::settled(&b.shared, &b.guard, &condition) {
            Some(1.) => return Ok(()),
            Some(_) => return Err("degenerate polygon triangle".into()),
            None => {}
        }
        let trial = b.loop_cases.as_mut().filter(|t| !t.active.is_empty()).ok_or("dynamic polygon scale")?;
        if !trial.try_contours {
            trial.needs_contours = true;
            return Err("dynamic polygon scale".into());
        }
        contour_domain(b, condition)
    }

    /// Successive radii must be quarter turns. Library rotations often
    /// produce a few ulps of difference between nominally parallel sides.
    /// Check all four corners, retaining the actual source coordinates.
    fn square(&self) -> Result<([f64; 2], f64)> {
        let center = std::array::from_fn(|i| (self.q[0][i] + self.q[2][i]) * 0.5);
        let [x, y] = [self.q[0][0] - center[0], self.q[0][1] - center[1]];
        let r = x.hypot(y) * std::f64::consts::FRAC_1_SQRT_2;
        if !r.is_normal() || r > 1e12 {
            return Err("invalid square inradius".into());
        }
        let s = self.twice_area.signum();
        for (point, delta) in self.q.iter().zip([[x, y], [-s * y, s * x], [-x, -y], [s * y, -s * x]]) {
            for axis in 0..2 {
                let error = (point[axis] - center[axis]) - delta[axis];
                if !error.is_finite() || error.abs() > r * (32. * f64::EPSILON) {
                    return Err("expected square contour".into());
                }
            }
        }
        Ok((center, r))
    }

    /// Opposite side lengths are the incenter's barycentric weights.
    fn circle(&self) -> Result<([f64; 2], f64)> {
        if N == 4 {
            return self.square();
        }
        let side = |i: usize| {
            let p = self.q[(i + 1) % 3];
            let q = self.q[(i + 2) % 3];
            (p[0] - q[0]).hypot(p[1] - q[1])
        };
        let weights = [side(0), side(1), side(2)];
        let perimeter = weights.iter().sum::<f64>();
        let r = self.twice_area.abs() / perimeter;
        let center = std::array::from_fn(|axis| self.q.iter().zip(weights).map(|(p, w)| p[axis] * w).sum::<f64>() / perimeter);
        if !r.is_normal() || r > 1e12 {
            return Err("invalid triangle inradius".into());
        }
        Ok((center, r))
    }
}

/// A change in the count of destination polygons is structural. Both
/// counts must run the whole view, including reads of the returned IDs.
fn survives(b: &Builder, radius: &str, offset: &str) -> Result<bool> {
    if let (Ok(r), Ok(d)) = (number(radius), number(offset)) {
        return Ok(r + d > 0.);
    }
    if numeric(offset).is_some_and(|d| d >= 0.) {
        return Ok(true);
    }
    let test = b.shared.keep(format!("({radius})>({})", frame::scale(offset, -1.)))?;
    let answer = b.shared.answered(test.clone());
    if let Some(x) = cases::settled(&b.shared, &b.guard, &answer) {
        return Ok(x != 0.);
    }
    if b.shared.on && b.shared.choice.borrow().is_none() {
        b.shared.choice.replace(Some(Replay { test, cut: false }));
    }
    Err("dynamic polygon resize count".into())
}

impl Polygon {
    pub(super) fn orient_scaled<const N: usize>(&mut self, b: &mut Builder) -> Result<()> {
        charge(b, 8 * N)?;
        let shape = Scaled::<N>::read(&self.points)?;
        shape.nonzero(b)?;
        if shape.twice_area < 0. {
            self.points[1..].reverse();
            self.marks.reverse();
        }
        Ok(())
    }

    pub(super) fn resize_scaled<const N: usize>(&self, b: &mut Builder, distance: &str) -> Result<Vec<Self>> {
        charge(b, 48)?;
        if numeric(distance) == Some(0.) {
            return Ok(vec![self.clone()]);
        }
        let shape = Scaled::<N>::read(&self.points)?;
        let (center, r) = shape.circle()?;
        let sign = shape.sign(b);
        let scale = &shape.scale;
        let length = match sign {
            Some(s) => frame::scale(scale, s),
            None => b.shared.keep(format!("abs({scale})"))?,
        };
        let radius = b.shared.keep(frame::scale(&length, r))?;
        if !survives(b, &radius, distance)? {
            return Ok(Vec::new());
        }
        // All displaced support lines meet the rays from the
        // incenter at the same ratio. Avoid division by the live scale.
        let delta = match sign {
            Some(s) => frame::scale(distance, s),
            None => b.shared.keep(format!("if(({scale})<(0),{},{distance})", frame::scale(distance, -1.)))?,
        };
        let calc = reckon::Reckon(&b.shared);
        let mut moved = self.clone();
        for (vertex, q) in moved.points.iter_mut().zip(shape.q) {
            for (k, v) in vertex.iter_mut().enumerate() {
                let by = (q[k] - center[k]) / r;
                if !by.is_finite() || by.abs() > 1e12 {
                    return Err("invalid triangle offset".into());
                }
                *v = calc.sum(v, &frame::scale(&delta, by))?;
                if v.parse::<f64>().is_ok() && numeric(v).is_none() {
                    return Err("invalid polygon coordinate".into());
                }
            }
        }
        Ok(vec![moved])
    }
}

#[test]
fn polygon_scope_square_preserves_closed_edges_and_rejects_skew_vertices() {
    let mut b = Builder::new();
    b.shared.on = true;
    let coords =
        |points: [&str; 10]| points.as_chunks::<2>().0.iter().flat_map(|xy| [xy[0], xy[1], "0"].map(str::to_string)).collect::<Vec<_>>();
    let tags = ["1", "2", "3", "4", "5"].map(str::to_string);
    let xy = coords(["1", "0", "0", "1", "-1", "0", "0", "-1", "1", "0"]);
    let diamond = Polygon::read(&mut b, &xy, 5, 0, &tags).unwrap();
    let grown = diamond.resize(&mut b, "1").unwrap();
    assert_eq!(grown[0].infos(), tags);
    let vertices = grown[0].vertices();
    assert!((number(&vertices[0]).unwrap() - 1. - 2_f64.sqrt()).abs() < 1e-12);
    assert_eq!(vertices[..3], vertices[12..]);
    assert!(diamond.resize(&mut b, "-1").unwrap().is_empty());
    let skew = coords(["0", "0", "1", "0", "Width", "1", "0", "1", "0", "0"]);
    assert_eq!(Polygon::read(&mut b, &skew, 5, 0, &tags).err().as_deref(), Some("dynamic polygon vertex order"));
    assert!(b.needs.borrow().iter().any(|need| need.formula.contains("Width")));
}

#[test]
fn polygon_scope_triangle_proves_joined_coordinates_and_keeps_the_scale_sign() {
    let mut b = Builder::new();
    b.shared.on = true;
    let joined = |yes: &str, no: &str| b.shared.named(format!("if((Count)=(3),{yes},{no})"), 0).unwrap();
    let x = joined("(R)*(4)", "(S)*(4)");
    let y = joined("(R)*(3)", "(S)*(3)");
    let close = joined("0", "2");
    let coords = ["0", "0", "0", &x, "0", "0", "0", &y, "0", &close, "0", "0"].map(str::to_owned);
    let marks = ["7", "8", "9", "11"].map(str::to_owned);
    for (test, first) in [("(R)>(0)", "-1"), ("(R)<(0)", "1")] {
        b.guard = Some(format!("and((Count)=(3),{test})"));
        let stored = Polygon::read(&mut b, &coords, 4, 0, &marks).unwrap();
        let grown = stored.resize(&mut b, "1").unwrap();
        let vertices = grown[0].vertices();
        assert_eq!(vertices[0], first);
        assert!(vertices[3].contains('R') && vertices[7].contains('R'));
        assert_eq!(&vertices[..3], &vertices[9..]);
        assert_eq!(grown[0].infos(), marks);
    }
    b.guard = Some("(R)>(0)".into());
    assert!(Polygon::read(&mut b, &coords, 4, 0, &marks).is_err());
    b.guard = Some("(Count)=(3)".into());
    assert!(Polygon::read(&mut b, &coords, 4, 0, &marks).is_err());
    assert!(b.needs.borrow().is_empty());
}
