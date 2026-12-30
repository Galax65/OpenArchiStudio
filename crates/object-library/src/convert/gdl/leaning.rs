//! Prisms whose top or sides lean: a top on a plane of its own, a roof of one thickness, sides each at an angle of its own.
use super::prism::Plane;
use super::section::same;
use super::*;
use reckon::{Body, P2, P3, Reckon, known};

/// Where the sides of an outline meet that each moved in by a distance of its own. The outline turns to the left.
fn inset(points: &[[f64; 2]], by: &[f64]) -> Result<Vec<[f64; 2]>> {
    let n = points.len();
    let way = |k: usize| {
        let (a, b) = (points[k], points[(k + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length > 1e-6 { Ok([dx / length, dy / length]) } else { Err("empty polygon side".to_owned()) }
    };
    let ways = (0..n).map(way).collect::<Result<Vec<_>>>()?;
    let corner = |k: usize| {
        let last = (k + n - 1) % n;
        let ([ax, ay], [bx, by_]) = (ways[last], ways[k]);
        let turn = ax * by_ - ay * bx;
        // A point `u` along the side before and `v` along the one after lies this far inside of both.
        let [dx, dy] = if turn.abs() < 1e-9 {
            if (by[last] - by[k]).abs() > 1e-6 {
                return Err("sides in line that lean apart".to_owned());
            }
            [-ay * by[last], ax * by[last]]
        } else {
            let (p, q) = (by[last], by[k]);
            [(p * bx - q * ax) / turn, (p * by_ - q * ay) / turn]
        };
        Ok([points[k][0] + dx, points[k][1] + dy])
    };
    (0..n).map(corner).collect()
}

/// A rectangle can have extra corners along two opposite sides. When the planes
/// are level across its varying span, keeping the stations in place and sorting
/// the two ends of the span gives exactly the forward or reversed ring.
fn moving_span(b: &Builder, ring: &mut [P2], planes: [&Plane; 2]) -> Result<bool> {
    let Some(u) = (0..2).find(|&i| planes.iter().all(|p| p.slope[i] == 0.)) else { return Ok(false) };
    if ring.len() < 4 || !ring.len().is_multiple_of(2) || planes.iter().any(|p| number(&p.z).is_err()) {
        return Ok(false);
    }
    let v = 1 - u;
    let (a, c) = ring.split_at_mut(ring.len() / 2);
    let (x, y) = (&a[0][u], &c[0][u]);
    if number(x).is_ok() && number(y).is_ok() || same(x, y) {
        return Ok(false);
    }
    let (Ok(first), Ok(second)) = (number(&a[0][v]), number(&a[1][v])) else { return Ok(false) };
    let rising = second > first;
    let mut last = None;
    for (p, q) in a.iter().zip(c.iter().rev()) {
        let Ok(at) = number(&p[v]) else { return Ok(false) };
        if number(&q[v]) != Ok(at) || !same(&p[u], x) || !same(&q[u], y) {
            return Ok(false);
        }
        if last.is_some_and(|prev| at == prev || rising != (at > prev)) {
            return Ok(false);
        }
        // The difference is linear between stations and constant across the span.
        if planes[1].at(v, at / 1000.)? <= planes[0].at(v, at / 1000.)? {
            return Ok(false);
        }
        last = Some(at);
    }
    let r = Reckon(&b.shared);
    let low = r.name(format!("min({x},{y})"))?;
    let high = r.name(format!("max({x},{y})"))?;
    let (a, c) = if rising == (u == 0) { (c, a) } else { (a, c) };
    for (side, end) in [(a, low), (c, high)] {
        for p in side {
            p[u].clone_from(&end);
        }
    }
    Ok(true)
}

impl Context<'_> {
    /// The body between two sets of rings, corner over corner, each ring an outline or a hole that turns against it.
    fn loft(&mut self, b: &mut Builder, frame: &Frame, low: &[Vec<P3>], high: &[Vec<P3>]) -> Result<()> {
        let mut body = Body::default();
        let low = low.iter().map(|ring| body.corners(ring)).collect::<Result<Vec<_>>>()?;
        let high = high.iter().map(|ring| body.corners(ring)).collect::<Result<Vec<_>>>()?;
        for (a, c) in low.iter().zip(&high) {
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                body.strip([a[i], a[j]], [c[i], c[j]]);
            }
        }
        body.face(low.into_iter().map(|ring| ring.into_iter().rev().collect()));
        body.face(high);
        self.cover(b, frame, body)
    }

    /// The rings of an outline whose first one turns to the left, in millimetres.
    fn rings(&self, b: &mut Builder, rows: &[String], planes: Option<[&Plane; 2]>) -> Result<Vec<Vec<P2>>> {
        let mut rings = self.lines(b, rows, true)?.into_iter().map(|line| line.into_points()).collect::<Vec<_>>();
        if let (Some(planes), [ring]) = (planes, rings.as_mut_slice())
            && moving_span(b, ring, planes)?
        {
            return Ok(rings);
        }
        let fixed = |x: &str| b.fixed::<f64>(x, "dynamic outline of a body");
        let first = rings.first().ok_or("empty polygon")?.iter().map(|[x, y]| Ok([fixed(x)?, fixed(y)?])).collect::<Result<Vec<_>>>()?;
        let around = |k: usize| first[k][0] * first[(k + 1) % first.len()][1] - first[k][1] * first[(k + 1) % first.len()][0];
        let back = (0..first.len()).map(around).sum::<f64>() < 0.;
        if back {
            for ring in &mut rings {
                ring.reverse();
            }
        }
        Ok(rings)
    }

    /// A prism between two planes, each of them level or leaning.
    pub(super) fn tilted(&mut self, b: &mut Builder, frame: &Frame, planes: [&Plane; 2], rows: &[String]) -> Result<()> {
        let rings = self.rings(b, rows, Some(planes))?;
        let r = Reckon(&b.shared);
        let height = |plane: &Plane, [x, y]: &P2| -> Result<String> {
            let ([u, v], base) = (plane.slope.map(|x| x.to_string()), mm(&known(b, &plane.z)));
            let start = -1000. * (plane.slope[0] * plane.origin[0] + plane.slope[1] * plane.origin[1]);
            let along = r.sum(&r.times(x, &u)?, &r.times(y, &v)?)?;
            r.name(r.sum(&r.sum(&base, &start.to_string())?, &along)?)
        };
        let at = |plane: &Plane| -> Result<Vec<Vec<P3>>> {
            let place = |p: &P2| Ok([p[0].clone(), p[1].clone(), height(plane, p)?]);
            rings.iter().map(|ring| ring.iter().map(place).collect()).collect()
        };
        let (mut low, mut high) = (at(planes[0])?, at(planes[1])?);
        // The one that is lower on the whole is the base.
        let sum = |rings: &[Vec<P3>]| rings.iter().flatten().filter_map(|p| number(&p[2]).ok()).sum::<f64>();
        if sum(&high) < sum(&low) {
            std::mem::swap(&mut low, &mut high);
        }
        self.loft(b, frame, &low, &high)
    }

    /// A roof of one thickness over a plane that rises to the left of a line, its sides square to it.
    pub(super) fn pitched(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, line @ .., thickness] = args.get(..8).ok_or("invalid roof")? else { return Err("invalid roof".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let rows = args[8..].as_chunks::<4>().0;
        if !(3..=512).contains(&count) || args.len() != 8 + count * 4 {
            return Err("invalid roof".into());
        }
        let mut corners = Vec::with_capacity(count * 3);
        for [x, y, lean, status] in rows {
            if b.fixed::<f64>(lean, "dynamic side of a roof")? != 0. {
                return Err("roof with leaning sides".into());
            }
            corners.extend([x.clone(), y.clone(), status.clone()]);
        }
        // The line comes first, then how high it is and how steep the plane.
        let plane = Plane::read(b, line)?;
        let rings = self.rings(b, &corners, None)?;
        let r = Reckon(&b.shared);
        let start = -1000. * (plane.slope[0] * plane.origin[0] + plane.slope[1] * plane.origin[1]);
        let base = r.sum(&mm(&known(b, &plane.z)), &start.to_string())?;
        let [u, v] = plane.slope;
        let steep = 1. / (1. + u * u + v * v).sqrt();
        let normal = [-u * steep, -v * steep, steep].map(|x| x.to_string());
        let thickness = r.name(mm(&known(b, thickness)))?;
        let low = |[x, y]: &P2| -> Result<P3> {
            let along = r.sum(&r.times(x, &u.to_string())?, &r.times(y, &v.to_string())?)?;
            Ok([x.clone(), y.clone(), r.name(r.sum(&base, &along)?)?])
        };
        let low = rings.iter().map(|ring| ring.iter().map(low).collect()).collect::<Result<Vec<Vec<P3>>>>()?;
        let high = low.iter().map(|ring| ring.iter().map(|p| r.shift(p, &thickness, &normal)).collect()).collect::<Result<Vec<_>>>()?;
        self.loft(b, frame, &low, &high)
    }

    /// A prism whose sides lean each at its own angle. Its outline is the one it has at the top.
    pub(super) fn spread(&mut self, b: &mut Builder, frame: &Frame, height: &str, rows: &[String]) -> Result<()> {
        let why = "dynamic leaning side";
        let height = b.fixed::<f64>(height, why)? * 1000.;
        let (mut points, mut leans) = (Vec::new(), Vec::new());
        for [x, y, lean, status, _] in rows.as_chunks::<5>().0 {
            let status = b.whole(status, "dynamic polygon edge")?;
            if status / 100 != 0 {
                return Err("curved prism with leaning sides".into());
            }
            let (at, lean) = ([b.fixed::<f64>(x, why)? * 1000., b.fixed::<f64>(y, why)? * 1000.], b.fixed::<f64>(lean, why)?);
            if lean.abs() > 89.9 {
                return Err("invalid leaning side".into());
            }
            let near = |p: &[f64; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) < 1e-6;
            // The last corner may only say that the outline is closed.
            if status == -1 && points.first().is_some_and(near) {
                break;
            }
            points.push(at);
            leans.push(-lean.to_radians().tan() * height);
            if status == -1 {
                break;
            }
        }
        if points.len() < 3 || height == 0. || rows.len() / 5 > points.len() + 1 {
            return Err("invalid prism with leaning sides".into());
        }
        let around = |k: usize| points[k][0] * points[(k + 1) % points.len()][1] - points[k][1] * points[(k + 1) % points.len()][0];
        if (0..points.len()).map(around).sum::<f64>() < 0. {
            points.reverse();
            leans.reverse();
            // A side belongs to the corner it leaves.
            leans.rotate_left(1);
        }
        let base = inset(&points, &leans)?;
        let ring = |points: &[[f64; 2]], z: f64| vec![points.iter().map(|[x, y]| reckon::numbers([*x, *y, z])).collect::<Vec<P3>>()];
        let (low, high) = (ring(&base, 0.), ring(&points, height));
        if height < 0. { self.loft(b, frame, &high, &low) } else { self.loft(b, frame, &low, &high) }
    }

    /// A wall along the X axis with holes in it.
    pub(super) fn straight(&mut self, b: &mut Builder, mut frame: Frame, args: &[String]) -> Result<()> {
        let [height, x1, x2, x3, x4, thickness, _, _, _, _, count, rows @ ..] = args else { return Err("invalid wall".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let Some((holes, [cuts, ..])) = rows.split_at_checked(count.min(256) * 5) else { return Err("invalid wall".into()) };
        if !same(x1, x4) || !same(x2, x3) || b.fixed::<f64>(cuts, "dynamic vertex count")? != 0. {
            return Err("wall with leaning ends".into());
        }
        let side = |[x, y, u, v]: [&String; 4], status: &str| {
            let corners = [[x, y], [u, y], [u, v], [x, v], [x, y]].into_iter().enumerate();
            corners.flat_map(|(k, [x, y])| [x.clone(), y.clone(), if k == 4 { "-1".into() } else { status.to_owned() }]).collect::<Vec<_>>()
        };
        let mut outline = side([x1, &"0".to_owned(), x2, height], "15");
        for [x, low, end, high, _] in holes.as_chunks::<5>().0 {
            outline.extend(side([x, low, end, high], "15"));
        }
        // Upright, with its thickness behind the axis.
        frame.model_transform("rotx", &["90".into()])?;
        let outline = self.outline(b, &mut frame, &outline, 3, false)?.filled()?;
        let form = outline.sketch(&frame, frame::sides(b))?;
        frame.extrude(b, form, &frame::scale(&mm(thickness), -1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_master_sloping_prism_keeps_divided_sides_across_the_moving_span() {
        let b = Builder::new();
        let base = Plane { z: "0".into(), slope: [0., 0.], origin: [0.; 2] };
        let top = Plane { z: "1".into(), slope: [0., 0.5], origin: [0.; 2] };
        let source = [["End", "0"], ["End", "80"], ["End", "320"], ["Start", "320"], ["Start", "80"], ["Start", "0"]]
            .map(|pair| pair.map(str::to_owned));
        let mut ring = source.clone();
        assert!(moving_span(&b, &mut ring, [&base, &top]).unwrap());
        assert_eq!(ring[1], ["max(End,Start)", "80"]);
        assert_eq!(ring[4], ["min(End,Start)", "80"]);
        let mut other = source.clone().map(|[x, y]| [y, x]);
        let side = Plane { z: "1".into(), slope: [0.5, 0.], origin: [0.; 2] };
        assert!(moving_span(&b, &mut other, [&base, &side]).unwrap());
        assert_eq!(other[1], ["80", "min(End,Start)"]);
        let crossing = Plane { z: "0.1".into(), slope: [0., -0.5], origin: [0.; 2] };
        assert!(!moving_span(&b, &mut source.clone(), [&base, &crossing]).unwrap());
        let mut folded = source.clone();
        for i in [1, 4] {
            folded[i][1] = "450".into();
        }
        assert!(!moving_span(&b, &mut folded, [&base, &top]).unwrap());
        for (index, axis, value) in [(0, 0, "NotEnd"), (3, 1, "300")] {
            let mut ring = source.clone();
            ring[index][axis] = value.into();
            assert!(!moving_span(&b, &mut ring, [&base, &top]).unwrap());
        }
    }

    #[test]
    fn sides_move_in_each_by_its_own_distance() {
        let square = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
        assert_eq!(inset(&square, &[1., 2., 3., 0.]).unwrap(), [[0., 1.], [8., 1.], [8., 7.], [0., 7.]]);
        let row = [[0., 0.], [5., 0.], [10., 0.], [10., 10.], [0., 10.]];
        assert_eq!(inset(&row, &[1., 1., 0., 0., 0.]).unwrap()[1], [5., 1.]);
        assert!(inset(&row, &[1., 2., 0., 0., 0.]).is_err());
    }
}
