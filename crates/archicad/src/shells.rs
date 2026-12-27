//! Extruded shells, however they lie: the profile on its own plane, the way it moves, the outline and the holes on planes of
//! theirs. All of a record is in the shell's own axes, which its matrix puts in the project.
use super::{Data, Id, Project, Result, construct, identify, native_guid, require, round};
use openarchistudio_core::{
    geom::P2,
    shells::{Cut, Frame, Path, Sheet},
    view3d::{P3, add, cross, dot, mul, unit},
};
use serde_json::{Value, json};

const JOIN: f64 = 0.005;
/// The observed barrel vault is made of tangents at ten-degree intervals. Its supporting wall follows those same planes,
/// including when the wall is the operator cutting other construction elements.
const PANELS: u16 = 36;

/// Two copies of one aperture remove material only once: the same contour, wherever it starts and whichever way it runs.
fn same_cut(a: &Cut, b: &Cut) -> bool {
    let sides = |c: &Cut| -> Vec<(P2, P2, f64)> {
        let (p, n) = (&c.path.points, c.path.points.len());
        (0..n).map(|i| (p[i], p[(i + 1) % n], c.path.arcs.get(i).copied().unwrap_or_default())).collect()
    };
    if a.sheet != b.sheet {
        return false;
    }
    let (a, b) = (sides(a), sides(b));
    let n = a.len();
    n == b.len()
        && (0..n).any(|i| {
            a.iter().enumerate().all(|(j, p)| {
                let q = b[(i + j) % n];
                p.0.dist(q.0) <= JOIN && p.1.dist(q.1) <= JOIN && (p.2 - q.2).abs() < 1e-8
            }) || a.iter().enumerate().all(|(j, p)| {
                let q = b[(i + n - j) % n];
                p.0.dist(q.1) <= JOIN && p.1.dist(q.0) <= JOIN && (p.2 + q.2).abs() < 1e-8
            })
        })
}

/// The three axes and the origin a matrix of three rows gives, its last column in metres.
fn matrix(v: Data<'_>, at: usize) -> Result<Frame> {
    let column = |k: usize| -> Result<P3> { Ok([v.number(at + 8 * k)?, v.number(at + 32 + 8 * k)?, v.number(at + 64 + 8 * k)?]) };
    let axes = [column(0)?, column(1)?, column(2)?];
    let square = (0..3).all(|i| (0..=i).all(|j| (dot(axes[i], axes[j]) - f64::from(u8::from(i == j))).abs() < 1e-6));
    require(square, "shell axes out of square")?;
    Ok(Frame { origin: [v.mm(at + 24)?, v.mm(at + 56)?, v.mm(at + 88)?], axes })
}

/// A contour's points, one more than its edges, and the degrees each edge turns. A record says of an outline or a hole that
/// it is one closed loop, and of a profile that it is none.
fn contour(v: Data<'_>, at: usize, loops: usize) -> Result<Path> {
    let n = v.int(at + 32)?;
    let count = v.int(at + 36)?;
    require((3..=2049).contains(&n) && count < n && v.int(at + 40)? == loops, "shell contour counts")?;
    let mut arcs = vec![0.; if count == 0 { 0 } else { n - 1 }];
    for j in 0..count {
        let i = at + 76 + 16 * (n + j);
        let k = v.int(i)?;
        require(k > 0 && k < n && v.int(i + 4)? == k + 1, "shell arc edge")?;
        let angle = v.number(i + 8)?.to_degrees();
        require(angle.abs() < 360. && angle.abs() > 1e-6, "shell contour angle")?;
        arcs[k - 1] = angle;
    }
    let points = (0..n).map(|i| v.point(at + 60 + 16 * i).map(|[u, w]| P2(u, w))).collect::<Result<Vec<_>>>()?;
    Ok(Path { points, arcs })
}

/// The closed contour at `at`, drawn on the plane of the matrix at `plane`, as a cut in the axes `own` of the shell. Both
/// planes are given in the record's axes.
fn cut(v: Data<'_>, at: usize, plane: usize, own: &Frame) -> Result<Cut> {
    let mut path = contour(v, at, 1)?;
    let last = path.points.pop().unwrap_or_default();
    require(path.points.first().is_some_and(|p| p.dist(last) <= JOIN), "open shell contour")?;
    let drawn = matrix(v, plane)?;
    let place = |p: P2| own.local(add(drawn.origin, add(mul(drawn.axes[0], p.0), mul(drawn.axes[1], p.1))));
    // Of the axes as the shell has them: a mirrored one's turn the other way round.
    let normal = cross(own.unturn(drawn.axes[0]), own.unturn(drawn.axes[1]));
    // It cuts to both sides of its plane: the side turned up is the one it is seen from.
    let under = normal[2] < -1e-9;
    let sheet = Sheet::facing(place(P2(0., 0.)).map(round), if under { mul(normal, -1.) } else { normal });
    let frame = sheet.frame();
    path.points.iter_mut().for_each(|p| {
        let [u, w, _] = frame.local(place(*p));
        *p = P2(round(u), round(w));
    });
    if under {
        path.arcs.iter_mut().for_each(|a| *a = -*a);
    }
    Ok(Cut { sheet, path })
}

/// The profile as it is drawn. The record closes it: over itself, or, `sides` being all four, along a base that is no part
/// of the shell.
fn profile(v: Data<'_>, tail: usize) -> Result<Path> {
    let mut path = contour(v, tail + 19, 0)?;
    path.points.pop();
    path.arcs.pop();
    match path.points.as_mut_slice() {
        [_, _] => {}
        [_, b, _, d] if v.int(tail + 169)? == 2 && b.dist(*d) <= JOIN => {
            path.points.pop();
        }
        [a, b, ..] if v.int(tail + 169)? == 4 && path.arcs.is_empty() && (a.1 - b.1).abs() <= JOIN => path.points[1..].reverse(),
        _ => return Err("unsupported shell return".into()),
    }
    require(path.length() > JOIN, "shell generator span")?;
    if path.arcs.iter().all(|a| *a == 0.) {
        path.arcs.clear();
    }
    Ok(path)
}

/// The shell a record describes, all but its type and its level, and how thick it is.
fn read(v: Data<'_>) -> Result<(Value, f64)> {
    let thickness = v.mm(135)?;
    let (size, vertices) = (v.int(438)?, v.int(477)?);
    let plane = match (size, vertices) {
        (59, 0) => 554,
        (271, 4) | (279, 5) | (319, 6) => 445 + size + 139 + (vertices - 4) * 27,
        _ => return Err("unsupported shell contour format".into()),
    };
    let count = v.int(plane + 98)?;
    require(count <= openarchistudio_core::shells::MAX_HOLES && thickness > 0., "shell cuts and thickness")?;
    let mut tail = plane + 102;
    let mut cuts = Vec::new();
    for _ in 0..count {
        let n = v.int(tail + 2)?;
        require(n >= 170 && tail + n + 6 <= v.0.len(), "shell cut record")?;
        cuts.push((tail + 17, tail + n - 102));
        tail += n + 6;
    }
    let (n, arcs) = (v.int(tail + 51)?, v.int(tail + 55)?);
    require(matches!(n, 3 | 5) && arcs <= 1 && (n == 3 || arcs == 0), "nonlinear shell generator")?;
    let profile = profile(v, tail)?;

    // Where the profile starts, the way it moves and the way its plane's x runs; its y is square to both.
    let at = tail + 207 + 32 * arcs + 29 * (n - 3);
    let (start, along) = (v.point::<3>(at)?, v.point::<3>(at + 24)?);
    let x = [v.number(at + 48)?, v.number(at + 56)?, v.number(at + 64)?];
    require(dot(along, along) > JOIN * JOIN && (dot(x, x) - 1.).abs() < 1e-6, "shell extrusion")?;
    require(v.number(at + 72)?.abs() + v.number(at + 80)?.abs() < 1e-6, "inclined shell ends")?;
    let up = cross(x, along);
    require(dot(up, up) > JOIN * JOIN, "shell extruded along its profile")?;

    // The same axes in the project. A mirrored shell's are right-handed again, and it runs the other way.
    let stands = matrix(v, 336)?;
    let (x, up, along) = (stands.turn(x), stands.turn(unit(up)), stands.turn(along));
    let axes = [x, cross(up, x), up];
    let own = Frame { origin: stands.out(start), axes };
    let (angle, tilt, roll) = own.angles();
    // The same, in the record's axes, which the outline and the holes are given in.
    let inside = Frame { origin: start, axes: axes.map(|a| stands.unturn(a)) };
    let outline = (vertices > 0).then(|| cut(v, 445, plane, &inside)).transpose()?;
    let mut holes = Vec::<Cut>::new();
    for (at, plane) in cuts {
        let hole = cut(v, at, plane, &inside)?;
        if !holes.iter().any(|h| same_cut(h, &hole)) {
            holes.push(hole);
        }
    }
    let along = own.unturn(along).map(round);
    // The record's body lies to the right of a straight profile unless it is turned over, and to the left of an arc: the
    // vault observed is drawn on its outer skin, which is where the wall under it stops.
    let right = (v.byte(tail + 4)? == 0) == profile.arcs.is_empty();
    let mut shell = json!({
        "at":[round(own.origin[0]),round(own.origin[1])],"offset":round(own.origin[2]),
        "angle":angle,"tilt":tilt,"roll":roll,
        "flip":right,
        "sweep":{"kind":"extruded","along":along},"outline":outline,"holes":holes,
    });
    if !profile.arcs.is_empty() {
        shell["segments"] = json!(PANELS);
    }
    shell["profile"] = json!(profile);
    Ok((shell, thickness))
}

impl Project<'_> {
    pub(super) fn shell(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let (mut shell, thickness) = read(v)?;
        let base = self.base(v, 183)?;
        let what = format!("shell {thickness} {base}");
        let material = match self.building_names.get(&base) {
            Some(name) => name.clone(),
            None => self.finish(self.materials[&base])?.to_owned(),
        };
        let name = self.type_name("shell", &what, &format!("{material} {thickness}"));
        if !self.types.contains_key(&what) {
            let layers = json!([{"function":"structure","material":material,"thickness":thickness}]);
            construct(&mut self.session, "type", &json!({"category":"shell","name":name,"layers":layers}))?;
            self.types.insert(what, name.clone());
        }
        shell["type"] = json!(name);
        shell["level"] = json!(native_guid(self.levels[&floor].source));
        let reply = construct(&mut self.session, "shell", &shell)?;
        identify(&mut self.session, &reply, id)?;
        let surface = self.finish(v.int(148)?)?.to_owned();
        if let Err(why) = construct(&mut self.session, "paint", &json!({"id":reply["id"],"material":surface})) {
            self.report.partial(id, &why);
        }
        // Where a plan's plane goes through one the source prints its outlines and no cut.
        let symbol = openarchistudio_core::project_layers::PlanSymbol {
            display: openarchistudio_core::project_layers::Representation::Outlines,
            ..Default::default()
        };
        self.session.model_mut().project_layers.symbols.insert(native_guid(id), symbol);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::shells::Shell;

    type Rows = [[f64; 4]; 3];
    const UPRIGHT: Rows = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

    /// A record under construction, metres.
    struct Record(Vec<u8>);
    impl Record {
        fn int(&mut self, at: usize, v: usize) {
            self.0[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
        fn real(&mut self, at: usize, v: &[f64]) {
            v.iter().enumerate().for_each(|(i, v)| self.0[at + 8 * i..at + 8 * i + 8].copy_from_slice(&v.to_le_bytes()));
        }
        /// A contour through `points` and back to the first, its edges in `arcs` (counted from one) turning so many radians.
        fn contour(&mut self, at: usize, points: &[[f64; 2]], arcs: &[(usize, f64)], loops: usize) {
            let n = points.len() + 1;
            [n, arcs.len(), loops].iter().enumerate().for_each(|(i, v)| self.int(at + 32 + 4 * i, *v));
            (0..n).for_each(|i| self.real(at + 60 + 16 * i, &points[i % points.len()]));
            for (j, (edge, turn)) in arcs.iter().enumerate() {
                let i = at + 76 + 16 * (n + j);
                self.int(i, *edge);
                self.int(i + 4, edge + 1);
                self.real(i + 8, &[*turn]);
            }
        }
    }

    /// An upright sheet 300 mm by 300 mm, 10 thick, its corner at the shell's own origin rounded off by one hole.
    fn sheet(stands: Rows) -> Record {
        let mut r = Record(vec![0; 1400]);
        r.real(135, &[0.01]);
        r.real(336, stands.as_flattened());
        [(438, 59), (554 + 98, 1), (656 + 2, 300)].iter().for_each(|(at, v)| r.int(*at, *v));
        r.contour(656 + 17, &[[0., 0.], [0.15, 0.], [0., 0.15]], &[(2, -std::f64::consts::FRAC_PI_2)], 1);
        r.real(656 + 300 - 102, [[1., 0., 0., 0.], [0., 0., 1., 0.], [0., 1., 0., 0.]].as_flattened());
        let tail = 656 + 306;
        r.contour(tail + 19, &[[0., 0.], [0.3, 0.]], &[], 0);
        r.real(tail + 207, &[0., 0., 0., 0., 0., 0.3, 1., 0., 0., 0., 0.]);
        r
    }

    fn made(r: &Record) -> (Shell, f64) {
        let (mut value, thickness) = read(Data(&r.0)).unwrap();
        value["type"] = json!("Sheet");
        value["level"] = json!(openarchistudio_core::ids::Guid::default());
        (serde_json::from_value(value).unwrap(), thickness)
    }

    #[test]
    fn a_hole_keeps_its_curve_in_a_mirrored_shell() {
        let round = 150. * 150. * (1. - std::f64::consts::FRAC_PI_4);
        for (stands, x) in [(UPRIGHT, 1.), ([[-1., 0., 0., 2.], UPRIGHT[1], UPRIGHT[2]], -1.)] {
            let (s, thickness) = made(&sheet(stands));
            assert_eq!((thickness, s.holes.len(), s.at), (10., 1, P2(if x < 0. { 2000. } else { 0. }, 0.)));
            let body = s.body(thickness, &[0., thickness]).unwrap();
            let volume: f64 = body.layers.iter().flatten().map(|[a, b, c]| dot(*a, cross(*b, *c)) / 6.).sum();
            let missing = 300. * 300. - volume / thickness;
            assert!((missing - round).abs() < 0.02 * round, "{missing} of {round}");
        }
    }

    #[test]
    fn an_arched_shell_is_drawn_on_its_outer_skin() {
        let mut r = Record(vec![0; 1400]);
        r.real(135, &[0.01]);
        r.real(336, UPRIGHT.as_flattened());
        r.int(438, 59);
        let tail = 656;
        r.contour(tail + 19, &[[2., 0.], [0., 0.]], &[(1, std::f64::consts::PI)], 0);
        r.real(tail + 207 + 32, &[0., 0., 0., 0., -3., 0., -1., 0., 0., 0., 0.]);
        let (s, thickness) = made(&r);
        let body = s.body(thickness, &[0., thickness]).unwrap();
        let frame = s.frame(0.);
        let reach = |mesh: &[[P3; 3]]| mesh.iter().flatten().map(|p| frame.out(*p)[2]).fold(0., f64::max);
        let (skin, whole) = (reach(&body.reference), reach(&body.layers[0]));
        assert!((1000. ..1005.).contains(&skin) && (whole - skin).abs() < 1e-6, "{skin} of {whole}");
    }

    #[test]
    fn a_contour_that_says_it_is_something_else_is_refused() {
        let at = 656 + 306 + 19;
        for (field, v) in [(at + 40, 1), (656 + 17 + 40, 0), (at + 32, 2), (656 + 17 + 32, usize::MAX), (554 + 98, 100_000)] {
            let mut r = sheet(UPRIGHT);
            r.int(field, v);
            assert!(read(Data(&r.0)).is_err(), "{v} at {field}");
        }
        let whole = sheet(UPRIGHT).0;
        assert!((0..whole.len() - 200).step_by(37).all(|n| read(Data(&whole[..n])).is_err() || n > 1250));
    }
}
