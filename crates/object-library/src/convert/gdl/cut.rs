//! Local CUTPLANE clips positive extrusions, independently of wall openings.
//! Only planes aligned with an object axis and fixed coordinates are supported.
use super::*;

pub(in super::super) enum Cut {
    Plane(Plane),
    Recess([[f64; 2]; 3]),
}

#[derive(Clone, Copy)]
pub(in super::super) struct Plane {
    axis: usize,
    at: f64,
    positive: bool,
}

fn scalar(b: &Builder, s: &str) -> Result<f64> {
    if let Ok(x) = number(s) {
        return Ok(x);
    }
    let value = expr::expr(b, s)?;
    number(&value).map_err(|_| {
        b.need(&value);
        "dynamic clip coordinate".into()
    })
}

impl Cut {
    pub(super) fn new(b: &Builder, mut frame: Frame, angle: f64) -> Result<Self> {
        frame.transform("rotx", &[angle.to_string()])?;
        // The plane contains local X and Y. Local positive Z determines
        // which side to discard, including when a parent is mirrored.
        let [x, y, z] = frame.axes;
        let axis = (0..3).find(|&i| x[i].abs() < 1e-10 && y[i].abs() < 1e-10 && z[i].abs() > 1e-10).ok_or("inclined cutting plane")?;
        Ok(Self::Plane(Plane { axis, at: scalar(b, &frame.at[axis])?, positive: z[axis] > 0. }))
    }

    // Only a rectangular prism parallel to the local normal. CUTFORM
    // measures the finite depth along a normalized direction in metres.
    pub(super) fn recess(b: &Builder, frame: &Frame, args: &[String]) -> Result<Self> {
        if args.len() != 19 || args[0] != "4" || args[1] != "1" || args[3] != "0" || args[4] != "0" {
            return Err("unsupported cutting solid".into());
        }
        let status = args[2].parse::<u8>().map_err(|_| "dynamic cutting solid")?;
        let direction = number(&args[5])?;
        let sign = direction.signum();
        let depth = number(&args[6])? * 1000.;
        let mut points = [[0.; 2]; 4];
        for (pt, row) in points.iter_mut().zip(args[7..].as_chunks::<3>().0) {
            if !matches!(row[2].parse::<u8>(), Ok(0..=63)) {
                return Err("curved cutting solid".into());
            }
            *pt = [number(&row[0])? * 1000., number(&row[1])? * 1000.];
        }
        let [a, b1, c, d] = points;
        if !(a[0] == b1[0] && b1[1] == c[1] && c[0] == d[0] && d[1] == a[1]
            || a[1] == b1[1] && b1[0] == c[0] && c[1] == d[1] && d[0] == a[0])
            || a[0] == c[0]
            || a[1] == c[1]
            || direction == 0.
            || status & 32 != 0
        {
            return Err("non-rectangular or intersecting cutting solid".into());
        }
        let (start, end) = match status & 24 {
            0 if depth > 0. => (0., depth * sign),
            16 => (depth * sign, -sign * f64::INFINITY),
            24 => (f64::NEG_INFINITY, f64::INFINITY),
            _ => return Err("unsupported cutting extent".into()),
        };
        let mut bounds = [[0.; 2]; 3];
        for (axis, [min, max]) in frame.axes.iter().zip([[a[0], c[0]], [a[1], c[1]], [start, end]]) {
            let mut active = (0..3).filter(|&i| axis[i].abs() > 1e-10);
            let Some(i) = active.next() else { return Err("degenerate cutting solid".into()) };
            if active.next().is_some() || bounds[i][0] != bounds[i][1] {
                return Err("inclined cutting solid".into());
            }
            let x = scalar(b, &frame.at[i])?;
            let (lo, hi) = (x + min * axis[i], x + max * axis[i]);
            bounds[i] = [lo.min(hi), lo.max(hi)];
        }
        Ok(Self::Recess(bounds))
    }
}

impl Plane {
    fn keep(&self, v: f64) -> bool {
        if self.positive { v <= self.at } else { v >= self.at }
    }

    fn contour(&self, pts: &mut Vec<[f64; 2]>, axis: usize) -> Result<()> {
        let mut start = *pts.last().ok_or("empty clip profile")?;
        let mut edges = 0;
        for end in std::mem::take(pts) {
            if self.keep(start[axis]) != self.keep(end[axis]) {
                edges += 1;
                // A single profile cannot represent disconnected fragments.
                if edges > 2 {
                    return Err("multiple cutting intervals".into());
                }
                let t = (self.at - start[axis]) / (end[axis] - start[axis]);
                let mut p = start;
                p[axis] = self.at;
                p[1 - axis] += t * (end[1 - axis] - start[1 - axis]);
                if t > 0. && t < 1. {
                    pts.push(p);
                }
            }
            if self.keep(end[axis]) {
                pts.push(end)
            }
            start = end;
        }
        Ok(())
    }
}

fn trim(b: &Builder, form: &mut Value, planes: &[Plane]) -> Result<bool> {
    if form.get("axis").is_some() || form.get("void").is_some() {
        return Err("unsupported cut body".into());
    }
    let [_, v, w] = match form["plane"].as_str() {
        Some("xy") => [0, 1, 2],
        Some("xz") => [0, 2, 1],
        Some("yz") => [1, 2, 0],
        _ => return Err("unknown clip plane".into()),
    };
    let numeric = |v: &Value| scalar(b, v.as_str().ok_or("invalid clip coordinate")?);
    let mut lo = numeric(&form["from"])?;
    let mut hi = numeric(&form["to"])?;
    let mut points = None;
    for cut in planes {
        if cut.axis == w {
            if cut.positive {
                hi = hi.min(cut.at)
            } else {
                lo = lo.max(cut.at)
            }
            if lo >= hi {
                return Ok(false);
            }
            continue;
        }
        let axis = usize::from(cut.axis == v);
        if let Some(circle) = form.get("circle") {
            let at = numeric(&circle["centre"][axis])?;
            let radius = numeric(&circle["radius"])?;
            match (cut.keep(at - radius), cut.keep(at + radius)) {
                (true, true) => continue,
                (false, false) => return Ok(false),
                _ => return Err("clipped circular profile".into()),
            }
        }
        if points.is_none() {
            let vertices = form["profile"].as_array().ok_or("clipped compound profile")?;
            points = Some(vertices.iter().map(|p| Ok([numeric(&p[0])?, numeric(&p[1])?])).collect::<Result<Vec<_>>>()?);
        }
        let vertices = points.as_mut().ok_or("missing clip profile")?;
        cut.contour(vertices, axis)?;
        if vertices.len() < 3 {
            return Ok(false);
        }
    }
    form["from"] = json!(lo.to_string());
    form["to"] = json!(hi.to_string());
    if let Some(points) = points {
        form["profile"] = json!(points.into_iter().map(|p| p.map(|n| n.to_string())).collect::<Vec<_>>());
    }
    Ok(true)
}

pub(in super::super) fn clip(b: &mut Builder, mut form: Value) -> Result<()> {
    // Intersect positive shapes with every half space first. For a box
    // difference, keep each exterior slice and pass only its complement
    // on to the next face. The slices have disjoint interiors.
    let planes: Vec<_> = b
        .cuts
        .iter()
        .filter_map(|cut| match cut {
            Cut::Plane(p) => Some(*p),
            _ => None,
        })
        .collect();
    if !trim(b, &mut form, &planes)? {
        return Ok(());
    }
    let mut pieces = vec![form];
    for cut in &b.cuts {
        let Cut::Recess(bounds) = cut else { continue };
        let mut outside = Vec::new();
        for mut core in pieces {
            'faces: for (axis, interval) in bounds.iter().enumerate() {
                for (face, &at) in interval.iter().enumerate() {
                    if !at.is_finite() {
                        continue;
                    }
                    let positive = face == 0;
                    let mut slice = core.clone();
                    if trim(b, &mut slice, &[Plane { axis, at, positive }])? {
                        outside.push(slice);
                        if outside.len() > 64 {
                            return Err("cutting fragment limit".into());
                        }
                    }
                    if !trim(b, &mut core, &[Plane { axis, at, positive: !positive }])? {
                        break 'faces;
                    }
                }
            }
        }
        pieces = outside;
    }
    for piece in pieces {
        b.step()?;
        b.append("forms", piece)?;
    }
    Ok(())
}
