//! Bodies between sections: RULED as a blend, TUBE as a sweep along its path.
use super::*;

pub(super) fn lines(points: &[[String; 2]], closed: bool) -> Value {
    let edges = points.windows(2).map(|pair| json!({"start":pair[0],"end":pair[1]}));
    let last = points.first().zip(points.last()).filter(|_| closed).map(|(first, last)| json!({"start":last,"end":first}));
    edges.chain(last).collect()
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a == b || algebra::together(a, -1., b).is_some_and(|x| x.abs() < 1e-9)
}

type P2 = [f64; 2];

/// A surface with nothing at its end has no native form that follows the inputs.
const OPEN: &str = "a body open at its end drawn closed";

fn known(values: &[String]) -> bool {
    values.iter().all(|v| number(v).is_ok())
}

/// Whether an outline moved inwards by `hill`, in millimetres, is still there. One turned in anywhere keeps each of its sides.
fn roundable(outline: &[P2], hill: f64) -> Result<()> {
    const NEAR: f64 = 1e-6;
    let mut ring = outline.to_vec();
    ring.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < NEAR);
    let n = ring.len();
    let next = |k: usize| (k + 1) % n;
    let twice: f64 = (0..n).map(|k| ring[k][0] * ring[next(k)][1] - ring[k][1] * ring[next(k)][0]).sum();
    if n < 3 || twice.abs() < NEAR {
        return Err("empty outline".into());
    }
    if twice < 0. {
        ring.reverse();
    }
    // The way each side runs.
    let ways: Vec<P2> = (0..n)
        .map(|k| [ring[next(k)][0] - ring[k][0], ring[next(k)][1] - ring[k][1]])
        .map(|[x, y]| [x / x.hypot(y).max(NEAR), y / x.hypot(y).max(NEAR)])
        .collect();
    let turn = |k: usize| ways[k][0] * ways[next(k)][1] - ways[k][1] * ways[next(k)][0];
    let left = if (0..n).any(|k| turn(k) < -1e-8) {
        // What the corners at both ends take of a side when it moves in, for each millimetre it does.
        let takes = |k: usize| turn(k) / (1. + ways[k][0] * ways[next(k)][0] + ways[k][1] * ways[next(k)][1]).max(1e-3);
        (0..n).all(|k| {
            let long = (ring[next(k)][0] - ring[k][0]).hypot(ring[next(k)][1] - ring[k][1]);
            long > hill * (takes(k) + takes((k + n - 1) % n)) + NEAR
        })
    } else {
        // The half-planes behind the sides moved in have something in common.
        let mut kept = ring.clone();
        for (p, way) in ring.iter().zip(&ways) {
            let depth = |q: P2| (q[1] - p[1]) * way[0] - (q[0] - p[0]) * way[1] - hill;
            let mut cut: Vec<P2> = Vec::new();
            for (j, p) in kept.iter().enumerate() {
                let q = kept[(j + 1) % kept.len()];
                let (d, e) = (depth(*p), depth(q));
                if d >= 0. {
                    cut.push(*p);
                }
                if d.min(e) < 0. && d.max(e) > 0. {
                    let k = d / (d - e);
                    cut.push([p[0] + (q[0] - p[0]) * k, p[1] + (q[1] - p[1]) * k]);
                }
            }
            kept = cut;
        }
        (0..kept.len()).map(|k| (kept[k], kept[(k + 1) % kept.len()])).map(|(p, q)| p[0] * q[1] - p[1] * q[0]).sum::<f64>() > 1.
    };
    if left { Ok(()) } else { Err("a hill wider than its prism".into()) }
}

impl Context<'_> {
    /// A round bar along an arc in the XZ plane that sets off up the Z axis.
    pub(super) fn elbow(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [bend, angle, radius] = args else { return Err("invalid elbow".into()) };
        let bend = mm(bend);
        let part = |of: String, by: &str| match number(&of) {
            Ok(k) => frame::scale(by, k),
            Err(_) => frame::product(by, &of),
        };
        let turned = |name: &str| match (number(angle), name) {
            (Ok(a), "sin") => a.to_radians().sin().to_string(),
            (Ok(a), _) => (1. - a.to_radians().cos()).to_string(),
            (Err(_), "sin") => format!("sin({angle})"),
            (Err(_), _) => format!("(1-cos({angle}))"),
        };
        let back = number(angle).map_or_else(|_| format!("(0-({angle}))"), |a| (-a).to_string());
        let path =
            json!([{"start":["0", "0"],"end":[limited(part(turned("cos"), &bend))?, limited(part(turned("sin"), &bend))?],"turn":back}]);
        let mut form = json!({
            "plane":"xz",
            "sketch":path,
            "sweep":{"profile":[{"centre":[0, 0],"radius":mm(radius)}]},
            "circle_segments":frame::sides(b),
            "material":b.surface,
        });
        frame.hold(&mut form)?;
        b.body(form)
    }

    /// A prism bent onto a cylinder below the axes' own plane. No native form is one, so it is drawn as faces that follow the
    /// axes; what it is made of must not depend on the inputs.
    pub(super) fn bent(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, depth, radius, rows @ ..] = args else { return Err("invalid bent prism".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        if !(2..=512).contains(&count) || rows.len() != count * 3 {
            return Err("invalid bent prism".into());
        }
        let [depth, radius] = [b.fixed::<f64>(depth, "dynamic bent prism")? * 1000., b.fixed::<f64>(radius, "dynamic bent prism")? * 1000.];
        if depth == 0. || radius == 0. {
            self.warn("zero-volume primitive omitted");
            return Ok(());
        }
        let lines = self.lines(b, rows, true)?;
        let rings = lines.iter().map(|line| line.plain(b, "dynamic bent prism")).collect::<Result<Vec<_>>>()?;
        b.steps += rings.iter().map(Vec::len).sum::<usize>();
        b.step()?;
        let sides = b.vars.get(RESOL).and_then(|n| number(n).ok()).map_or(36, |n| n.clamp(3., 256.) as usize);
        let mesh = bent::bent(sides, depth, radius, &rings)?;
        if mesh.is_empty() || !bent::closed(&mesh) {
            return Err("open bent prism".into());
        }
        let mut form = json!({"mesh":mesh,"material":b.surface});
        frame.hold(&mut form)?;
        b.body(form)
    }

    /// A prism whose top edge is rounded: its outline swept up, with a round end. What no such end fits comes back as the
    /// fields of a plain prism.
    pub(super) fn hilled(&mut self, b: &mut Builder, frame: &Frame, args: &[String], header: usize) -> Result<Option<Vec<String>>> {
        let ([count, height, angle, hill, ..], Some(points)) = (args, args.get(header..)) else {
            return Err("invalid hilled prism".into());
        };
        let plain = || Some([&[count.clone(), height.clone()], points].concat());
        if same(hill, "0") {
            return Ok(plain());
        }
        let mut outline = || -> Result<Vec<[String; 2]>> {
            if number(angle)? != 0. || number(height).is_ok_and(|x| x <= 0.) || number(hill).is_ok_and(|x| x < 0.) {
                return Err("sloped hill".into());
            }
            if algebra::together(height, -1., hill).is_some_and(|left| left < -1e-9) {
                return Err("hill higher than its prism".into());
            }
            let mut rows = Vec::with_capacity(points.len());
            for point in points.as_chunks::<3>().0 {
                // Curves and holes would need their own rounding.
                if !(0..128).contains(&b.fixed::<i32>(&point[2], "dynamic polygon edge")?) {
                    return Err("compound outline".into());
                }
                // Along the path up, the section's first direction is the Y axis.
                rows.extend([point[1].clone(), point[0].clone(), point[2].clone()]);
            }
            let Outline { mut rings, .. } = self.outline(b, &mut Frame::default(), &rows, 3, false)?.filled()?;
            let (mut ring, _) = rings.pop().ok_or("empty outline")?;
            // Rounded corners begin and end where the sides do.
            ring.dedup_by(|a, b| same(&a[0], &b[0]) && same(&a[1], &b[1]));
            if ring.len() > 1 && same(&ring[0][0], &ring[ring.len() - 1][0]) && same(&ring[0][1], &ring[ring.len() - 1][1]) {
                ring.pop();
            }
            let known: Result<Vec<P2>> = ring.iter().map(|p| Ok([number(&p[0])?, number(&p[1])?])).collect();
            if let (Ok(ring), Ok(hill)) = (known, number(hill)) {
                roundable(&ring, hill * 1000.)?;
            }
            Ok(ring)
        };
        let Ok(ring) = outline() else {
            self.warn("rounded prism edge omitted");
            return Ok(plain());
        };
        let mut form = json!({
            "plane":"yz",
            "sketch":[{"start":["0", "0"],"end":["0", mm(height)]}],
            "sweep":{"profile":lines(&ring, true)},
            "end_radius":mm(hill),
            "material":b.surface,
        });
        frame.hold(&mut form)?;
        b.body(form)?;
        Ok(None)
    }

    /// Half an ellipsoid over the axes' own plane: half a ball, drawn out to its height.
    pub(super) fn ellipsoid(&mut self, b: &mut Builder, mut frame: Frame, args: &[String]) -> Result<()> {
        let [height, radius] = args else { return Err("invalid ellipsoid".into()) };
        if !same(height, radius) {
            let by = match (number(height), number(radius)) {
                (Ok(h), Ok(r)) => (h / r).to_string(),
                _ => format!("({height})/({radius})"),
            };
            frame.model_transform("mulz", &[limited(by)?])?;
        }
        let r = mm(radius);
        let mut form = json!({
            "plane":"xz",
            "sketch":[{"start":["0", "0"],"end":[r, "0"]}, {"start":[r, "0"],"end":["0", r],"turn":"90"}, {"start":["0", r],"end":["0", "0"]}],
            "axis":[["0", "0"], ["0", "1"]],
            "circle_segments":frame::sides(b),
            "to":360,
            "material":b.surface,
        });
        frame.hold(&mut form)?;
        b.body(form)
    }

    /// A line drawn beside the X axis, turned about it. The faces at its ends reach the axis.
    pub(super) fn revolve(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, angle, mask, points @ ..] = args else { return Err("invalid revolved body".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(2..=256).contains(&count) || points.len() != count * 3 {
            return Err("invalid revolved body".into());
        }
        let (first, last) = (&points[..3], &points[points.len() - 3..]);
        let whole = same(angle, "360");
        let ends = whole || mask & 12 == 12;
        if skin::circle(points) || same(&first[0], &last[0]) && same(&first[1], &last[1]) {
            // The line comes back to its start, and needs no axis to close it.
            if !ends {
                return self.turned(b, frame, angle, mask, points);
            }
            let outline = self.outline(b, &mut Frame::default(), points, 3, false)?.filled()?;
            return Self::spun(b, frame, outline, angle);
        }
        let open = |bit: i32, point: &[String]| mask & bit == 0 && !same(&point[1], "0");
        if open(1, first) || open(2, last) || !ends {
            if known(points) && number(angle).is_ok() {
                return self.turned(b, frame, angle, mask, points);
            }
            self.warn(OPEN);
        }
        let mut rows = points.to_vec();
        for end in [last, first] {
            if !same(&end[1], "0") {
                rows.extend([end[0].clone(), "0".into(), "15".into()]);
            }
        }
        rows.extend([first[0].clone(), first[1].clone(), "-1".into()]);
        let outline = self.outline(b, &mut Frame::default(), &rows, 3, false)?.filled()?;
        Self::spun(b, frame, outline, angle)
    }

    /// An outline turned about the X axis.
    fn spun(b: &mut Builder, frame: &Frame, outline: Outline, angle: &str) -> Result<()> {
        let mut form = outline.sketch(&Frame::default(), frame::sides(b))?;
        form["axis"] = json!([["0", "0"], ["1", "0"]]);
        form["circle_segments"] = frame::sides(b);
        form["to"] = json!(angle);
        form["material"] = json!(b.surface);
        frame.hold(&mut form)?;
        b.body(form)
    }

    pub(super) fn ruled(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, mask, points @ ..] = args else { return Err("invalid ruled surface".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(2..=256).contains(&count) || points.len() != count * 6 {
            return Err("invalid ruled surface".into());
        }
        // The base is drawn in the axes' own plane, each point with a status. The other curve is anywhere.
        let (base, top) = points.split_at(count * 3);
        if count == 2 {
            return self.between(b, frame, base, top, mask);
        }
        let ring = |points: &[String]| points.as_chunks::<3>().0.iter().map(|p| [mm(&p[0]), mm(&p[1])]).collect::<Vec<_>>();
        let (mut low, mut high) = (ring(base), ring(top));
        let meets = |ring: &[[String; 2]]| {
            ring.first().zip(ring.last()).is_some_and(|(first, last)| first.iter().zip(last).all(|(a, b)| same(a, b)))
        };
        let round = meets(&low) && meets(&high);
        if mask & 3 == 0 || !round && mask & 4 == 0 {
            return self.between(b, frame, base, top, mask);
        }
        if round {
            low.pop();
            high.pop();
        }
        if mask & 3 != 3 || low.len() < 3 {
            return self.between(b, frame, base, top, mask);
        }
        let height = &top[2];
        if top.as_chunks::<3>().0.iter().any(|p| !same(&p[2], height)) {
            return self.between(b, frame, base, top, mask);
        }
        let mut span = ["0".to_owned(), mm(height)];
        if number(height).is_ok_and(|z| z < 0.) {
            std::mem::swap(&mut low, &mut high);
            span.swap(0, 1);
        }
        let mut form = json!({"sketch":lines(&low, true),"top":lines(&high, true),"from":span[0],"to":span[1],"material":b.surface});
        frame.hold(&mut form)?;
        b.body(form)
    }

    /// A prism whose top is its base moved by a vector.
    pub(super) fn extrude(&mut self, b: &mut Builder, mut frame: Frame, args: &[String]) -> Result<()> {
        let [count, dx, dy, dz, mask, points @ ..] = args else { return Err("invalid extruded body".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(2..=512).contains(&count) || points.len() != count * 3 {
            return Err("invalid extruded body".into());
        }
        let ends = (&points[..2], &points[points.len() - 3..points.len() - 1]);
        let drawn = skin::circle(points) || mask & 4 != 0 || points[2..].iter().step_by(3).any(|s| s == "-1");
        let meets = drawn || ends.0.iter().zip(ends.1).all(|(a, b)| same(a, b));
        if !meets || mask & 3 != 3 && known(points) && known(&args[1..4]) {
            return self.moved(b, &frame, [dx, dy, dz], mask, points);
        }
        if mask & 3 != 3 {
            self.warn(OPEN);
        }
        let mut height = dz.clone();
        if !same(dx, "0") || !same(dy, "0") {
            let way = [dx, dy, dz].map(|v| b.fixed::<f64>(v, "dynamic extrusion direction"));
            let way = [way[0].clone()?, way[1].clone()?, way[2].clone()?];
            height = way.iter().fold(0_f64, |sum, x| sum.hypot(*x)).to_string();
            frame.lean(way)?;
        }
        let outline = self.outline(b, &mut frame, points, 3, false)?.filled()?;
        let form = outline.sketch(&frame, frame::sides(b))?;
        frame.extrude(b, form, &mm(&height))
    }

    pub(super) fn tube(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [corners, stations, mask, rest @ ..] = args else { return Err("invalid tube".into()) };
        let corners = b.fixed::<usize>(corners, "dynamic vertex count")?;
        let stations = b.fixed::<usize>(stations, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if corners < 2 || stations < 4 {
            self.warn("tubes with nowhere to go not drawn");
            return Ok(());
        }
        if !(2..=256).contains(&corners) || !(4..=256).contains(&stations) || rest.len() != corners * 3 + stations * 4 {
            return Err("invalid tube".into());
        }
        let (section, path) = rest.split_at(corners * 3);
        let [u, v, "901", radius, "360", "4000" | "4001"] = section.iter().map(String::as_str).collect::<Vec<_>>()[..] else {
            return self.pipe(b, frame, mask, section, path);
        };
        if mask & 3 != 3 || !same(u, "0") || !same(v, "0") {
            return self.pipe(b, frame, mask, section, path);
        }
        // The first and last stations only say how the ends lean.
        let mut points: Vec<&[String]> = Vec::new();
        for station in path.as_chunks::<4>().0.iter().map(|p| &p[..3]) {
            if points.last().is_none_or(|last| !last.iter().zip(station).all(|(a, b)| same(a, b))) {
                points.push(station);
            }
        }
        if points.len() < stations {
            return self.pipe(b, frame, mask, section, path);
        }
        let straight = |a: &[String], b: &[String], c: &[String]| {
            let part = |p: &[String], k: usize| number(&p[k]).ok();
            let way = |p: &[String], q: &[String]| Some([0, 1, 2].map(|k| part(q, k).zip(part(p, k)).map(|(x, y)| x - y)));
            let (Some([Some(x), Some(y), Some(z)]), Some([Some(u), Some(v), Some(w)])) = (way(a, b), way(b, c)) else { return false };
            let across = (y * w - z * v).hypot(z * u - x * w).hypot(x * v - y * u);
            across <= 1e-6 * x.hypot(y).hypot(z) * u.hypot(v).hypot(w)
        };
        let n = points.len();
        if !straight(points[0], points[1], points[2]) || !straight(points[n - 3], points[n - 2], points[n - 1]) {
            self.warn("tube ends drawn square to its path");
        }
        let points = &points[1..n - 1];
        let Some(level) = (0..3).find(|&k| points.iter().all(|p| same(&p[k], &points[0][k]))) else {
            return self.pipe(b, frame, mask, section, path);
        };
        let (plane, [i, j]) = [("yz", [1, 2]), ("xz", [0, 2]), ("xy", [0, 1])][level];
        let mut frame = frame.clone();
        let shift = [0, 1, 2].map(|k| if k == level { points[0][k].as_str() } else { "0" });
        frame.at = frame.point(shift[0], shift[1], shift[2]);
        let path: Vec<_> = points.iter().map(|p| [mm(&p[i]), mm(&p[j])]).collect();
        let mut form = json!({
            "plane":plane,
            "sketch":lines(&path, false),
            "sweep":{"profile":[{"centre":[0, 0],"radius":mm(radius)}]},
            "circle_segments":frame::sides(b),
            "material":b.surface,
        });
        frame.hold(&mut form)?;
        b.body(form)
    }
}
