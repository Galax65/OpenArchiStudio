//! SPRISM_ describes the top plane through a directed line. SPRISM_{2}
//! also specifies the bottom plane. A flat pair reduces to the usual
//! polygon path. For a bevel constant along one local axis, extrude its
//! side elevation instead of silently flattening the end faces.
use super::*;

struct Plane {
    z: String,
    // Source coordinates in metres, signed rise per metre of X and Y.
    slope: [f64; 2],
    origin: [f64; 2],
}

impl Plane {
    fn flat(z: String) -> Self {
        Self { z, slope: [0.; 2], origin: [0.; 2] }
    }

    fn read(args: &[String]) -> Result<Self> {
        let [x, y, xe, ye, z, angle] = args else { return Err("invalid prism plane".into()) };
        let angle = number(angle).map_err(|_| "dynamic prism slope")?;
        if angle == 0. {
            return Ok(Self::flat(z.clone()));
        }
        let [x, y, xe, ye] = [number(x)?, number(y)?, number(xe)?, number(ye)?];
        let (dx, dy) = (xe - x, ye - y);
        let len = dx.hypot(dy);
        if len <= 1e-12 || angle.abs() >= 90. {
            return Err("invalid inclined prism plane".into());
        }
        let rise = angle.to_radians().tan() / len;
        Ok(Self { z: z.clone(), slope: [-dy * rise, dx * rise], origin: [x, y] })
    }

    fn at(&self, axis: usize, v: f64) -> Result<f64> {
        let z = number(&self.z).map_err(|_| "dynamic inclined prism height")? + self.slope[axis] * (v - self.origin[axis]);
        if !z.is_finite() || z.abs() > 1e9 {
            return Err("inclined prism height limit".into());
        }
        Ok(z)
    }
}

/// Normalise a flat pair into PRISM_ fields, or emit a bevel directly.
pub(super) fn translate(b: &mut Builder, frame: &mut Frame, args: &[String], pair: bool) -> Result<Option<Vec<String>>> {
    let (header, stride) = if pair { (13, 4) } else { (7, 3) };
    let n = args.first().ok_or("missing prism size")?.parse::<usize>().map_err(|_| "dynamic prism size")?;
    if !(3..=128).contains(&n) || args.len() != header + n * stride {
        return Err("invalid sloped prism arguments".into());
    }
    let top = Plane::read(&args[1..7])?;
    let bottom = if pair { Plane::read(&args[7..13])? } else { Plane::flat("0".into()) };
    let rows = args[header..].chunks_exact(stride);
    if top.slope == [0.; 2] && bottom.slope == [0.; 2] {
        let height = match (number(&top.z), number(&bottom.z)) {
            // SPRISM_ constrains the upper plane to Z >= 0. With two
            // reference planes the sign is meaningful. Frame::extrude orders
            // the bounds, including for a negative sweep.
            (Ok(hi), Ok(lo)) if !pair && hi < lo => return Err("inverted prism planes".into()),
            (Ok(hi), Ok(lo)) => (hi - lo).to_string(),
            _ if bottom.z == "0" => top.z,
            _ => format!("({})-({})", top.z, bottom.z),
        };
        frame.at = frame.point("0", "0", &mm(&bottom.z));
        let mut fields = vec![n.to_string(), height];
        for row in rows {
            fields.extend_from_slice(&row[..3]);
        }
        return Ok(Some(fields));
    }

    // One sweep is exact only when both planes are level along the
    // same axis and the base is the Cartesian product of two intervals.
    let u = (0..2).find(|&i| top.slope[i] == 0. && bottom.slope[i] == 0.).ok_or("oblique prism reference lines")?;
    let v = 1 - u;
    if !(4..=5).contains(&n) {
        return Err("non-rectangular sloped prism".into());
    }
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    let mut corners = Vec::with_capacity(n);
    for (i, row) in rows.enumerate() {
        let mask = row[2].parse::<i32>().map_err(|_| "dynamic prism edge")?;
        if !(mask == -1 && i + 1 == n || mask >= 0 && mask & !79 == 0) {
            return Err("curved or compound sloped prism".into());
        }
        let p = [number(&row[0])?, number(&row[1])?];
        for j in 0..2 {
            bounds[j][0] = bounds[j][0].min(p[j]);
            bounds[j][1] = bounds[j][1].max(p[j]);
        }
        corners.push(p);
    }
    if corners.last() == corners.first() {
        corners.pop();
    }
    let [a, b1, c, d] = corners.as_slice() else { return Err("invalid prism corners".into()) };
    if a[0] == c[0]
        || a[1] == c[1]
        || !((a[0] == b1[0] && b1[1] == c[1] && c[0] == d[0] && d[1] == a[1])
            || (a[1] == b1[1] && b1[0] == c[0] && c[1] == d[1] && d[0] == a[0]))
    {
        return Err("non-rectangular sloped prism".into());
    }
    let [start, end] = bounds[u];
    let [left, right] = bounds[v];
    let mut side = Frame { rotations: frame.rotations.clone(), at: frame.at.clone(), axes: [frame.axes[v], frame.axes[2], frame.axes[u]] };
    let mm = |n: f64| (n * 1000.).to_string();
    side.at = side.point("0", "0", &mm(start));
    let mut section = Vec::with_capacity(4);
    let mut sign = 0.;
    for at in [left, right] {
        let (a, b) = (bottom.at(v, at)?, top.at(v, at)?);
        if (b - a).abs() > 1e-12 {
            let orientation = (b - a).signum();
            if !pair && orientation < 0. || sign != 0. && sign != orientation {
                return Err("crossing prism planes".into());
            }
            sign = orientation;
        }
        let (lo, hi) = (a.min(b), a.max(b));
        section.push(side.profile(&mm(at), &mm(lo))?);
        if hi > lo + 1e-12 {
            section.push(side.profile(&mm(at), &mm(hi))?);
        }
    }
    if section.len() < 3 {
        return Err("empty sloped prism".into());
    }
    // Trace bottom to top on the left, top to bottom on the right.
    if section.len() == 4 {
        section.swap(2, 3);
    }
    side.extrude(b, json!({"profile":section}), &mm(end - start))?;
    Ok(None)
}
