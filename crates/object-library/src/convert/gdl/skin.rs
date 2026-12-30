//! Bodies drawn by their faces alone: a line in a plane carried from place to place. For what no native sweep can say, such as
//! a surface that holds no volume. Their corners follow the inputs.
use super::*;
use reckon::{Body, P2, P3, Reckon, known, numbers};

/// One line of a section in millimetres, and whether it comes back to its start.
pub(super) struct Line {
    points: Vec<P2>,
    closed: bool,
    /// A full circle, which turns to the left.
    round: bool,
}

impl Line {
    pub(super) fn into_points(self) -> Vec<P2> {
        self.points
    }

    /// Its points as numbers.
    pub(super) fn plain(&self, b: &Builder, why: &str) -> Result<Vec<[f64; 2]>> {
        self.points.iter().map(|[x, y]| Ok([b.fixed::<f64>(x, why)?, b.fixed::<f64>(y, why)?])).collect()
    }
}

/// The faces between lines carried from station to station.
struct Skin<'a> {
    lines: &'a [Line],
    /// Each station's points, line by line.
    stations: Vec<Vec<Vec<P3>>>,
    /// Whether the first and the last station are closed by a face.
    ends: [bool; 2],
    /// Whether the last station goes on to the first.
    round: bool,
}

/// What must be known to tell one shape from another.
fn number_of(b: &Builder, raw: &str) -> Result<f64> {
    b.fixed::<f64>(raw, "dynamic surface")
}

/// A length in millimetres.
fn length(b: &Builder, raw: &str) -> String {
    mm(&known(b, raw))
}

/// Which way a closed line turns, and how much it holds.
fn twice(b: &Builder, line: &Line) -> Result<f64> {
    if line.round {
        return Ok(1.);
    }
    let points = line.points.iter().map(|[x, y]| Ok([number_of(b, x)?, number_of(b, y)?])).collect::<Result<Vec<_>>>()?;
    Ok((0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()])).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum())
}

/// Whether two points are one, as far as the inputs let it be told.
fn near(a: &[String], b: &[String], by: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| a == b || algebra::together(a, -1., b).is_some_and(|x| x.abs() < by))
}

/// Whether a section is one full circle: its centre, then its radius all the way round.
pub(super) fn circle(rows: &[String]) -> bool {
    matches!(rows, [_, _, at, _, turn, code] if at == "901" || at == "900")
        && matches!(rows, [.., turn, code] if turn.trim_start_matches('-') == "360" && matches!(code.as_str(), "4000" | "4001" | "4015" | "4075"))
}

impl Skin<'_> {
    fn body(&self) -> Result<Body> {
        let mut body = Body::default();
        let mut stations = Vec::with_capacity(self.stations.len());
        for station in &self.stations {
            stations.push(station.iter().map(|line| body.corners(line)).collect::<Result<Vec<_>>>()?);
        }
        let count = stations.len();
        for k in 0..count - usize::from(!self.round) {
            let (from, to) = (&stations[k], &stations[(k + 1) % count]);
            for (line, (a, b)) in self.lines.iter().zip(from.iter().zip(to)) {
                for i in 0..a.len() - usize::from(!line.closed) {
                    let j = (i + 1) % a.len();
                    body.strip([a[i], a[j]], [b[i], b[j]]);
                }
            }
        }
        if let Some(first) = stations.first().filter(|_| self.ends[0]) {
            body.face(first.iter().map(|ring| ring.iter().rev().copied().collect()));
        }
        if let Some(last) = stations.last().filter(|_| self.ends[1]) {
            body.face(last.iter().cloned());
        }
        Ok(body)
    }
}

impl Context<'_> {
    pub(super) fn sides(b: &Builder) -> usize {
        b.vars.get(RESOL).and_then(|n| number(n).ok()).map_or(36, |n| n.clamp(3., 72.) as usize)
    }

    /// A section's lines from rows of two coordinates and a status. `joined` when an open one goes back to its start.
    pub(super) fn lines(&self, b: &mut Builder, rows: &[String], joined: bool) -> Result<Vec<Line>> {
        let sides = Self::sides(b);
        let mut lines: Vec<Line> = Vec::new();
        let mut points: Vec<P2> = Vec::new();
        let mut path = contour::Path::of_chords(360. / sides as f64);
        let frame = Frame::default();
        let count = rows.len() / 3;
        for (index, row) in rows.as_chunks::<3>().0.iter().enumerate() {
            let flag = b.whole(&row[2], "dynamic polygon edge")?;
            let row = [known(b, &row[0]), known(b, &row[1])];
            let onward = path.onward(flag / 100 * 100, &row, b)?;
            // Where a contour starts is said as its first corner is.
            let starts = points.is_empty() && flag / 100 == 6;
            let code = if onward.is_some() || starts { 0 } else { flag / 100 * 100 };
            let row = onward.unwrap_or(row);
            let mut whole = None;
            match code {
                900 if points.is_empty() => {
                    path.centre = number(&row[0]).ok().zip(number(&row[1]).ok()).map(|(x, y)| [x, y]);
                    path.pivot = Some(row);
                }
                4000 if points.is_empty() && number(&row[1]).is_ok_and(|turn| turn.abs() == 360.) => {
                    whole = Some((path.pivot.clone().ok_or("missing circle centre")?, mm(&row[0])));
                }
                0 => {
                    let next = [mm(&row[0]), mm(&row[1])];
                    if points.last() != Some(&next) {
                        if path.line(&row, &frame, points.is_empty()) {
                            points.pop();
                        }
                        points.push(next);
                    }
                }
                code => {
                    if code == 900 {
                        path.pivot = Some(row.clone());
                    }
                    path.curve(code, &row, b, &frame, &mut points, None)?;
                }
            }
            if let Some(([u, v], radius)) = whole {
                let r = Reckon(&b.shared);
                let around = |i: usize| -> Result<P2> {
                    let [s, c] = r.turn(&(360. * i as f64 / sides as f64).to_string())?;
                    Ok([r.sum(&mm(&u), &r.times(&radius, &c)?)?, r.sum(&mm(&v), &r.times(&radius, &s)?)?])
                };
                lines.push(Line { points: (0..sides).map(around).collect::<Result<_>>()?, closed: true, round: true });
                continue;
            }
            if points.is_empty() || flag != -1 && index + 1 != count {
                continue;
            }
            let mut line = std::mem::take(&mut points);
            let mut closed = joined;
            while line.len() > 2 && near(&line[0], &line[line.len() - 1], 1e-3) {
                line.pop();
                closed = true;
            }
            if line.len() < 2 {
                return Err("empty polygon".into());
            }
            lines.push(Line { points: line, closed: closed && lines.is_empty() || !lines.is_empty(), round: false });
            path = contour::Path::of_chords(360. / sides as f64);
        }
        // A hole turns against its outline.
        if let Some((outline, holes)) = lines.split_first_mut().filter(|(_, holes)| !holes.is_empty()) {
            let way = twice(b, outline)?;
            for hole in holes {
                if twice(b, hole)? * way > 0. {
                    hole.points.reverse();
                }
            }
        }
        // Every station reads them.
        for x in lines.iter_mut().flat_map(|line| line.points.iter_mut().flatten()) {
            *x = Reckon(&b.shared).name(std::mem::take(x))?;
        }
        if lines.is_empty() { Err("empty polygon".into()) } else { Ok(lines) }
    }

    pub(super) fn cover(&mut self, b: &mut Builder, frame: &Frame, body: Body) -> Result<()> {
        b.steps += body.len();
        b.step()?;
        body.draw(b, frame)
    }

    /// A line turned about the X axis, drawn as faces.
    pub(super) fn turned(&mut self, b: &mut Builder, frame: &Frame, angle: &str, mask: i32, rows: &[String]) -> Result<()> {
        let angle = number_of(b, angle)?;
        let round = (angle.abs() - 360.).abs() < 1e-9;
        if angle.abs() < 1e-9 || angle.abs() > 360.001 {
            return Err("invalid revolved body".into());
        }
        let lines = self.lines(b, rows, false)?;
        let steps = ((angle.abs() / 360. * Self::sides(b) as f64).ceil() as usize).max(if round { 3 } else { 1 });
        let places = steps + usize::from(!round);
        let r = Reckon(&b.shared);
        let turns = (0..places).map(|k| r.turn(&(angle * k as f64 / steps as f64).to_string())).collect::<Result<Vec<_>>>()?;
        let at = |k: usize, [x, far]: &P2| -> Result<P3> { Ok([x.clone(), r.times(far, &turns[k][1])?, r.times(far, &turns[k][0])?]) };
        let place = |k: usize, line: &Line| line.points.iter().map(|p| at(k, p)).collect::<Result<Vec<_>>>();
        let stations = (0..places).map(|k| lines.iter().map(|line| place(k, line)).collect()).collect::<Result<_>>()?;
        let mut body = Skin { lines: &lines, stations, ends: [false; 2], round }.body()?;
        let off = |p: &P2| !number(&p[1]).is_ok_and(|x| x.abs() < 1e-9);
        let ends = [(0, true, 4), (places - 1, false, 8)].into_iter().filter(|(.., bit)| !round && mask & bit != 0);
        if let [Line { points, closed: false, .. }] = lines.as_slice()
            && let (Some(first), Some(last)) = (points.first(), points.last())
        {
            // The discs at its ends, then the faces from the line to the axis where it stops.
            for (disc, at_end, bit) in [(first, false, 1), (last, true, 2)] {
                if mask & bit != 0 && off(disc) {
                    let centre = body.corner(&[disc[0].clone(), "0".into(), "0".into()])?;
                    for k in 0..places - usize::from(!round) {
                        let (p, q) = (body.corner(&at(k, disc)?)?, body.corner(&at((k + 1) % places, disc)?)?);
                        body.face([if at_end { vec![centre, p, q] } else { vec![centre, q, p] }]);
                    }
                }
            }
            for (k, back, _) in ends {
                let mut ring = body.corners(&points.iter().map(|p| at(k, p)).collect::<Result<Vec<_>>>()?)?;
                for end in [last, first] {
                    if off(end) {
                        ring.push(body.corner(&[end[0].clone(), "0".into(), "0".into()])?);
                    }
                }
                if back {
                    ring.reverse();
                }
                body.face([ring]);
            }
        } else {
            for (k, back, _) in ends {
                let mut rings = Vec::with_capacity(lines.len());
                for line in &lines {
                    let mut ring = body.corners(&place(k, line)?)?;
                    if back {
                        ring.reverse();
                    }
                    rings.push(ring);
                }
                body.face(rings);
            }
        }
        self.cover(b, frame, body)
    }

    /// The faces of a prism that leans, or lacks an end.
    pub(super) fn moved(&mut self, b: &mut Builder, frame: &Frame, way: [&String; 3], mask: i32, rows: &[String]) -> Result<()> {
        let way = way.map(|x| length(b, x));
        let lines = self.lines(b, rows, mask & 4 != 0)?;
        let whole = lines.iter().all(|line| line.closed);
        let r = Reckon(&b.shared);
        let far = |p: &P2| -> Result<P3> { Ok([r.sum(&p[0], &way[0])?, r.sum(&p[1], &way[1])?, way[2].clone()]) };
        let base = lines.iter().map(|line| line.points.iter().map(flat).collect()).collect();
        let top = lines.iter().map(|line| line.points.iter().map(far).collect()).collect::<Result<_>>()?;
        let ends = [whole && mask & 1 != 0, whole && mask & 2 != 0];
        let body = Skin { lines: &lines, stations: vec![base, top], ends, round: false }.body()?;
        self.cover(b, frame, body)
    }

    /// A polygon's sides up to one point over the origin.
    pub(super) fn pyramid(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [count, height, mask, rows @ ..] = args else { return Err("invalid pyramid".into()) };
        let count = b.fixed::<usize>(count, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(3..=256).contains(&count) || rows.len() != count * 3 {
            return Err("invalid pyramid".into());
        }
        let peak: P3 = ["0".into(), "0".into(), length(b, height)];
        let lines = self.lines(b, rows, mask & 4 != 0)?;
        let base = lines.iter().map(|line| line.points.iter().map(flat).collect()).collect();
        let top = lines.iter().map(|line| vec![peak.clone(); line.points.len()]).collect();
        let body = Skin { lines: &lines, stations: vec![base, top], ends: [mask & 1 != 0, false], round: false }.body()?;
        self.cover(b, frame, body)
    }

    /// A section carried along a path, square to it, turning and growing from node to node.
    pub(super) fn sweep(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [corners, nodes, turn, grow, mask, rest @ ..] = args else { return Err("invalid sweep".into()) };
        let corners = b.fixed::<usize>(corners, "dynamic vertex count")?;
        let nodes = b.fixed::<usize>(nodes, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        let (turn, grow) = (known(b, turn), known(b, grow));
        if !(2..=256).contains(&corners) || !(2..=512).contains(&nodes) || rest.len() != (corners + nodes) * 3 {
            return Err("invalid sweep".into());
        }
        let lines = self.lines(b, &rest[..corners * 3], mask & 4 != 0)?;
        let r = Reckon(&b.shared);
        // The path sets off from the axes' own plane.
        let drop = length(b, &rest[corners * 3 + 2]);
        let mut path: Vec<P3> = Vec::with_capacity(nodes);
        for node in rest[corners * 3..].as_chunks::<3>().0 {
            let [x, y, z] = node.each_ref().map(|x| length(b, x));
            let node = [r.name(x)?, r.name(y)?, r.name(r.less(&z, &drop)?)?];
            if path.last().is_none_or(|last| !near(last, &node, 1e-9)) {
                path.push(node);
            }
        }
        let mut axes: [P3; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(numbers);
        let mut stations = Vec::with_capacity(path.len());
        let mut by = "1".to_owned();
        for (k, node) in path.iter().enumerate() {
            if k > 0 {
                let way = r.unit(&r.shift(node, "-1", &path[k - 1])?, &axes[2])?;
                axes = r.facing(&axes, way)?;
                by = r.name(r.times(&by, &grow)?)?;
            }
            let ways = r.turned([&axes[0], &axes[1]], &frame::scale(&turn, k as f64), &by)?;
            stations.push(station(r, &lines, node, &ways)?);
        }
        let whole = lines.iter().all(|line| line.closed);
        let ends = [whole && mask & 1 != 0, whole && mask & 2 != 0];
        let body = Skin { lines: &lines, stations, ends, round: false }.body()?;
        self.cover(b, frame, body)
    }

    /// A section of any shape along a path whose corners are mitred. Where it runs straight back it ends, and starts anew.
    pub(super) fn pipe(&mut self, b: &mut Builder, frame: &Frame, mask: i32, section: &[String], path: &[String]) -> Result<()> {
        let lines = self.lines(b, section, false)?;
        let r = Reckon(&b.shared);
        let mut nodes: Vec<(P3, String)> = Vec::new();
        let rows = path.as_chunks::<4>().0;
        let mut tips = Vec::with_capacity(2);
        for (k, node) in rows.iter().enumerate() {
            let [x, y, z] = [0, 1, 2].map(|i| r.name(length(b, &node[i])));
            let at = [x?, y?, z?];
            if k == 0 || k + 1 == rows.len() {
                tips.push((at, known(b, &node[3])));
            } else if nodes.last().is_none_or(|(last, _)| !near(last, &at, 1e-6)) {
                nodes.push((at, known(b, &node[3])));
            }
        }
        let ([first, .., last], [ahead, behind]) = (&nodes[..], &tips[..]) else {
            self.warn("tubes with nowhere to go not drawn");
            return Ok(());
        };
        // Its first and last points say how the ends lean. Where they say nothing the ends are square.
        let square = |tip: &(P3, String), end: &(P3, String), next: &(P3, String)| -> Result<(P3, String)> {
            let same = near(&tip.0, &end.0, 1e-6);
            Ok(if same { (r.shift(&end.0, "-1", &r.shift(&next.0, "-1", &end.0)?)?, tip.1.clone()) } else { tip.clone() })
        };
        let (ahead, behind) = (square(ahead, first, &nodes[1])?, square(behind, last, &nodes[nodes.len() - 2])?);
        nodes.insert(0, ahead);
        nodes.push(behind);
        let up = numbers([0., 0., 1.]);
        let mut ways: Vec<P3> = Vec::with_capacity(nodes.len() - 1);
        for pair in nodes.windows(2) {
            let way = r.unit(&r.shift(&pair[1].0, "-1", &pair[0].0)?, ways.last().unwrap_or(&up))?;
            ways.push(way);
        }
        // The section is read in U,W order. As in TUBEA, positive U
        // is to the left along the path. On a vertical run keep the
        // previous W projected into the section. If that too is vertical,
        // keep U instead, starting along local X for a vertical start.
        let first = numbers([1., 0., 0.]);
        let mut upright = up.clone();
        let mut axes: Vec<[P3; 2]> = Vec::with_capacity(ways.len());
        for way in &ways {
            let previous = axes.last().map_or(&first, |pair| &pair[0]);
            let other = r.cross(way, previous)?;
            upright = r.square_to(&up, way, &r.square_to(&upright, way, &other)?)?;
            axes.push([r.cross(&upright, way)?, upright.clone()]);
        }
        let mut runs = vec![Vec::with_capacity(nodes.len() - 2)];
        for k in 1..nodes.len() - 1 {
            let (node, turn) = &nodes[k];
            let (from, to) = (&ways[k - 1], &ways[k]);
            let mitre = r.unit(&r.shift(from, "1", to)?, to)?;
            // The first section is measured along the way it sets off, the others along the way they are reached.
            let (way, [u, w]) = if k == 1 { (to, &axes[k]) } else { (from, &axes[k - 1]) };
            let along = r.name(r.dot(&mitre, way)?)?;
            let mut place = |ways: [&P3; 2]| -> Result<()> {
                let ways = r.turned(ways, turn, "1")?;
                runs.last_mut().ok_or("invalid tube")?.push(station(r, &lines, node, &ways)?);
                Ok(())
            };
            if number(&along).is_ok_and(|x| x < 1e-3) {
                place([&axes[k - 1][0], &axes[k - 1][1]])?;
                runs.push(Vec::new());
                let ways = r.turned([&axes[k][0], &axes[k][1]], turn, "1")?;
                runs.last_mut().ok_or("invalid tube")?.push(station(r, &lines, node, &ways)?);
                continue;
            }
            place([&r.onto(u, &mitre, way, &along)?, &r.onto(w, &mitre, way, &along)?])?;
        }
        let whole = lines.iter().all(|line| line.closed);
        let last = runs.len() - 1;
        for (i, stations) in runs.into_iter().enumerate().filter(|(_, stations)| stations.len() > 1) {
            let ends = [whole && (i > 0 || mask & 1 != 0), whole && (i < last || mask & 2 != 0)];
            let body = Skin { lines: &lines, stations, ends, round: false }.body()?;
            self.cover(b, frame, body)?;
        }
        Ok(())
    }

    /// A section that stands upright on a path and keeps its width at each corner of it, in the plane that halves the corner.
    pub(super) fn level_pipe(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [corners, nodes, mask, rest @ ..] = args else { return Err("invalid tube".into()) };
        let corners = b.fixed::<usize>(corners, "dynamic vertex count")?;
        let nodes = b.fixed::<usize>(nodes, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if nodes < 3 || corners < 2 {
            self.warn("tubes with nowhere to go not drawn");
            return Ok(());
        }
        if !(2..=256).contains(&corners) || !(3..=1024).contains(&nodes) || rest.len() != (corners + nodes) * 3 {
            return Err("invalid tube".into());
        }
        let lines = self.lines(b, &rest[..corners * 3], false)?;
        let r = Reckon(&b.shared);
        let mut path: Vec<P3> = Vec::with_capacity(nodes);
        for node in rest[corners * 3..].as_chunks::<3>().0 {
            let [x, y, z] = node.each_ref().map(|x| r.name(length(b, x)));
            let node = [x?, y?, z?];
            if path.last().is_none_or(|last| !near(last, &node, 1e-6)) {
                path.push(node);
            }
        }
        let mut ways: Vec<P3> = Vec::with_capacity(path.len());
        for pair in path.windows(2) {
            let mut way = r.shift(&pair[1], "-1", &pair[0])?;
            way[2] = "0".into();
            ways.push(r.unit(&way, ways.last().unwrap_or(&numbers([1., 0., 0.])))?);
        }
        let up = numbers([0., 0., 1.]);
        let mut stations = Vec::with_capacity(path.len());
        for (node, pair) in path.iter().skip(1).zip(ways.windows(2)) {
            let along = r.unit(&r.shift(&pair[0], "1", &pair[1])?, &pair[1])?;
            // The section is measured to the left of the way.
            stations.push(station(r, &lines, node, &[[frame::scale(&along[1], -1.), along[0].clone(), "0".into()], up.clone()])?);
        }
        if stations.len() < 2 {
            return Err("invalid tube".into());
        }
        let whole = lines.iter().all(|line| line.closed);
        let ends = [whole && mask & 1 != 0, whole && mask & 2 != 0];
        let body = Skin { lines: &lines, stations, ends, round: false }.body()?;
        self.cover(b, frame, body)
    }

    /// A rectangle whose surface rises to a height at each point of a net over it.
    pub(super) fn net(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [width, depth, across, along, mask, heights @ ..] = args else { return Err("invalid mesh".into()) };
        let m = b.fixed::<usize>(across, "dynamic vertex count")?;
        let n = b.fixed::<usize>(along, "dynamic vertex count")?;
        let mask = b.fixed::<i32>(mask, "dynamic face mask")?;
        if !(2..=128).contains(&m) || !(2..=128).contains(&n) || heights.len() != m * n {
            return Err("invalid mesh".into());
        }
        let r = Reckon(&b.shared);
        let (width, depth) = (r.name(length(b, width))?, r.name(length(b, depth))?);
        let mut body = Body::default();
        let mut at = |i: usize, j: usize, z: String| -> Result<u32> {
            let share = |k: usize, of: usize| (k as f64 / (of - 1) as f64).to_string();
            body.corner(&[r.times(&width, &share(i, m))?, r.times(&depth, &share(j, n))?, z])
        };
        let mut top = vec![Vec::with_capacity(m); n];
        for (j, row) in top.iter_mut().enumerate() {
            for i in 0..m {
                row.push(at(i, j, r.name(length(b, &heights[j * m + i]))?)?);
            }
        }
        // Round the rectangle, against the clock as seen from above.
        let round: Vec<(usize, usize)> = (0..m - 1)
            .map(|i| (i, 0))
            .chain((0..n - 1).map(|j| (m - 1, j)))
            .chain((1..m).rev().map(|i| (i, n - 1)))
            .chain((1..n).rev().map(|j| (0, j)))
            .collect();
        let base = round.iter().map(|(i, j)| at(*i, *j, "0".into())).collect::<Result<Vec<_>>>()?;
        for rows in top.windows(2) {
            for i in 0..m - 1 {
                body.strip([rows[0][i], rows[0][i + 1]], [rows[1][i], rows[1][i + 1]]);
            }
        }
        if mask & 4 != 0 {
            for k in 0..round.len() {
                let next = (k + 1) % round.len();
                let over = |k: usize| top[round[k].1][round[k].0];
                body.strip([base[k], base[next]], [over(k), over(next)]);
            }
        }
        if mask & 1 != 0 {
            body.face([base.into_iter().rev().collect()]);
        }
        self.cover(b, frame, body)
    }

    /// A round tube that leaves another one or a ball. It sets off from their axis, so that it always meets them.
    pub(super) fn arm(&mut self, b: &mut Builder, mut frame: Frame, args: &[String]) -> Result<()> {
        let none = "0".to_owned();
        let (at, length, radius, angle) = match args {
            [_, radius, length, along, aside, angle] => ([&none, aside, along], length, radius, angle),
            [length, _, radius, _, aside] => ([&none, aside, &none], length, radius, &none),
            _ => return Err("invalid tube arm".into()),
        };
        self.warn("tube arm drawn from the axis of what it leaves");
        frame.at = frame.point(&mm(at[0]), &mm(at[1]), &mm(at[2]));
        if angle != "0" {
            frame.model_transform("roty", std::slice::from_ref(angle))?;
        }
        frame.workable(true)?.cylinder(b, &mm(length), &mm(radius))
    }

    /// A smooth patch between four lines, two against two.
    pub(super) fn coons(&mut self, b: &mut Builder, frame: &Frame, args: &[String]) -> Result<()> {
        let [across, along, _, points @ ..] = args else { return Err("invalid patch".into()) };
        let n = b.fixed::<usize>(across, "dynamic vertex count")?;
        let m = b.fixed::<usize>(along, "dynamic vertex count")?;
        if !(2..=128).contains(&n) || !(2..=128).contains(&m) || points.len() != (n + m) * 6 {
            return Err("invalid patch".into());
        }
        let r = Reckon(&b.shared);
        let mut at: Vec<P3> = Vec::with_capacity((n + m) * 2);
        for point in points.as_chunks::<3>().0 {
            let [x, y, z] = point.each_ref().map(|x| r.name(length(b, x)));
            at.push([x?, y?, z?]);
        }
        let ((first, second), (third, fourth)) = (at[..2 * n].split_at(n), at[2 * n..].split_at(m));
        let place = |i: usize, j: usize| -> Result<P3> {
            let (u, v) = (i as f64 / (n - 1) as f64, j as f64 / (m - 1) as f64);
            // The two ways across, less what the corners add to both.
            let parts = [
                (1. - v, &first[i]),
                (v, &second[i]),
                (1. - u, &third[j]),
                (u, &fourth[j]),
                (-(1. - u) * (1. - v), &first[0]),
                (-(1. - u) * v, &second[0]),
                (-u * (1. - v), &first[n - 1]),
                (-u * v, &second[n - 1]),
            ];
            let mut p = numbers([0.; 3]);
            for (share, from) in parts {
                p = r.shift(&p, &share.to_string(), from)?;
            }
            Ok(p)
        };
        let lines = [Line { points: vec![numbers([0.; 2]); n], closed: false, round: false }];
        let stations = (0..m).map(|j| Ok(vec![(0..n).map(|i| place(i, j)).collect::<Result<_>>()?])).collect::<Result<_>>()?;
        let body = Skin { lines: &lines, stations, ends: [false; 2], round: false }.body()?;
        self.cover(b, frame, body)
    }

    /// The faces between two lines of as many points, one in the axes' own plane and one anywhere.
    pub(super) fn between(&mut self, b: &mut Builder, frame: &Frame, base: &[String], top: &[String], mask: i32) -> Result<()> {
        let read = |points: &[String], level: bool| -> Vec<P3> {
            let place = |p: &[String; 3]| [length(b, &p[0]), length(b, &p[1]), if level { "0".into() } else { length(b, &p[2]) }];
            points.as_chunks::<3>().0.iter().map(place).collect()
        };
        let (mut low, mut high) = (read(base, true), read(top, false));
        let meets = |ring: &[P3]| ring.first().zip(ring.last()).is_some_and(|(a, b)| near(a, b, 1e-6));
        let round = meets(&low) && meets(&high);
        if round {
            low.pop();
            high.pop();
        }
        let closed = round || mask & 4 != 0;
        let lines = [Line { points: low.iter().map(|[x, y, _]| [x.clone(), y.clone()]).collect(), closed, round: false }];
        let ends = [closed && mask & 1 != 0, closed && mask & 2 != 0];
        let body = Skin { lines: &lines, stations: vec![vec![low], vec![high]], ends, round: false }.body()?;
        self.cover(b, frame, body)
    }
}

/// A section's lines at `node`, along the two directions it is measured in there.
fn station(r: Reckon<'_>, lines: &[Line], node: &P3, ways: &[P3; 2]) -> Result<Vec<Vec<P3>>> {
    let place = |[x, y]: &P2| r.shift(&r.shift(node, x, &ways[0])?, y, &ways[1]);
    lines.iter().map(|line| line.points.iter().map(place).collect()).collect()
}

fn flat([x, y]: &P2) -> P3 {
    [x.clone(), y.clone(), "0".into()]
}
