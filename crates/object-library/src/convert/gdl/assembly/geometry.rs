//! Faceted library geometry in its local frame, expressed in millimetres.
use super::Result;

pub(in crate::convert::gdl) type P = [f64; 3];
pub(in crate::convert::gdl) type Mesh = Vec<[P; 3]>;
const EPS: f64 = 1e-8;

/// A clipped or joined member must still bound a volume. In particular,
/// do not let an unmatched rim acquire a volume in a quantity takeoff.
pub(in crate::convert::gdl) fn closed(mesh: &Mesh) -> bool {
    let mut edges = std::collections::BTreeMap::new();
    for f in mesh {
        for i in 0..3 {
            let key = |p: P| p.map(|x| if x == 0. { 0 } else { x.to_bits() });
            let (a, b) = (key(f[i]), key(f[(i + 1) % 3]));
            let mask = if a < b { 1 } else { 2 };
            let edge = edges.entry((a.min(b), a.max(b))).or_insert(0_u8);
            if a == b || *edge & mask != 0 {
                return false;
            }
            *edge |= mask;
        }
    }
    edges.values().all(|&e| e == 3)
}

pub(in crate::convert::gdl) fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(in crate::convert::gdl) fn cross(a: P, b: P) -> P {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(in crate::convert::gdl) fn shift(a: P, k: f64, b: P) -> P {
    std::array::from_fn(|i| a[i] + k * b[i])
}
pub(in crate::convert::gdl) fn unit(a: P) -> Result<P> {
    let len = dot(a, a).sqrt();
    if !len.is_finite() || len < EPS {
        return Err("degenerate direction".into());
    }
    Ok(a.map(|x| x / len))
}

fn cap(mesh: &mut Mesh, points: &[P], reverse: bool) {
    for pair in points[1..].windows(2) {
        let [a, b] = if reverse { [pair[1], pair[0]] } else { [pair[0], pair[1]] };
        mesh.push([points[0], a, b]);
    }
}

fn connect(mesh: &mut Mesh, a: &[P], b: &[P]) {
    for i in 0..a.len() {
        let j = (i + 1) % a.len();
        mesh.extend([[a[i], a[j], b[j]], [a[i], b[j], b[i]]]);
    }
}

fn circle(sides: usize, r: f64) -> impl Iterator<Item = [f64; 2]> {
    (0..sides).map(move |i| {
        let (s, c) = (std::f64::consts::TAU * i as f64 / sides as f64).sin_cos();
        [c * r, s * r]
    })
}

pub(super) fn cylinder(sides: usize, r: f64, h: f64, limit: Option<Plane>) -> Result<Mesh> {
    if r <= 0. || h <= 0. {
        return Err("cylinder dimensions".into());
    }
    let mut bottom = Vec::new();
    let mut top = Vec::new();
    for [x, y] in circle(sides, r) {
        let z = if let Some(Plane(n, d)) = limit {
            if n[2] <= EPS {
                return Err("unsupported cylinder cut direction".into());
            }
            let z = (d - x * n[0] - y * n[1]) / n[2];
            if !(EPS..=h).contains(&z) {
                return Err("partial cylinder cut".into());
            }
            z
        } else {
            h
        };
        bottom.push([x, y, 0.]);
        top.push([x, y, z]);
    }
    let mut mesh = Vec::new();
    cap(&mut mesh, &bottom, true);
    connect(&mut mesh, &bottom, &top);
    cap(&mut mesh, &top, false);
    Ok(mesh)
}

/// The two outside stations only define the mitres. Project the first
/// circular section along each intervening segment to the next bisector.
pub(super) fn tube(sides: usize, args: &[f64], limit: Option<Plane>) -> Result<(Mesh, Vec<P>)> {
    let [2., count, mask, 0., 0., 901., radius, 360., 4001., rest @ ..] = args else { return Err("expected capped circular tube".into()) };
    if !matches!(*mask, 19. | 35. | 51.)
        || *radius <= 0.
        || rest.len() < 16
        || rest.len() > 1024
        || *count * 4. != rest.len() as f64
        || rest.len() % 4 != 0
        || sides * rest.len() > 32768
    {
        return Err("invalid tube path".into());
    }
    let points = rest
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            if p[3] != 0. {
                return Err("twisted tube section");
            }
            Ok([p[0], p[1], p[2]].map(|x| x * 1000.))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let rays = points.windows(2).map(|pair| unit(shift(pair[1], -1., pair[0]))).collect::<Result<Vec<_>>>()?;
    let axis = rays[0];
    let x = unit(if axis[0].hypot(axis[1]) < EPS { [1., 0., 0.] } else { [-axis[1], axis[0], 0.] })?;
    let y = cross(axis, x);
    let mut ring = circle(sides, *radius * 1000.).map(|[a, b]| shift(shift(points[1], a, x), b, y)).collect::<Vec<_>>();
    let mut rings = Vec::new();
    for (i, pair) in rays.windows(2).enumerate() {
        let normal = unit(shift(pair[0], 1., pair[1]))?;
        let den = dot(normal, pair[0]);
        if den < 1e-4 {
            return Err("reversing tube path".into());
        }
        let mut next = Vec::with_capacity(ring.len());
        for &p in &ring {
            let d = dot(normal, shift(points[i + 1], -1., p)) / den;
            if i != 0 && d <= EPS {
                return Err("overlapping tube sections".into());
            }
            next.push(shift(p, d, pair[0]));
        }
        ring = next;
        rings.push(ring.clone());
    }
    if let Some(Plane(n, d)) = limit {
        if rings[1..rings.len() - 1].iter().flatten().any(|&p| dot(n, p) > d + EPS) {
            return Err("unsupported cut across a tube bend".into());
        }
        let trim = |rim: &mut [P], inside: &[P]| -> Result<()> {
            if rim.iter().any(|&p| dot(n, p) > d + EPS) {
                for (p, &q) in rim.iter_mut().zip(inside) {
                    let (u, v) = (dot(n, *p) - d, dot(n, q) - d);
                    if u <= EPS || v >= -EPS {
                        return Err("partial cut across a tube end".into());
                    }
                    *p = shift(*p, u / (u - v), shift(q, -1., *p));
                }
            }
            Ok(())
        };
        let (start, rest) = rings.split_first_mut().ok_or("missing tube section")?;
        trim(start, &rest[0])?;
        let (end, rest) = rings.split_last_mut().ok_or("missing tube end")?;
        trim(end, &rest[rest.len() - 1])?;
    }
    let first = &rings[0];
    let mut mesh = Mesh::new();
    let mut open = Vec::new();
    if *mask == 35. {
        open = first.clone()
    } else {
        cap(&mut mesh, first, true)
    }
    for pair in rings.windows(2) {
        connect(&mut mesh, &pair[0], &pair[1])
    }
    let end = rings.last().ok_or("missing tube end")?;
    if *mask == 19. {
        open = end.clone()
    } else {
        cap(&mut mesh, end, false)
    }
    Ok((mesh, open))
}

pub(super) fn ruled(args: &[f64]) -> Result<Mesh> {
    let [count, 52., rest @ ..] = args else { return Err("unsupported ruled surface".into()) };
    if count.fract() != 0. || !(3.0..=512.0).contains(count) || *count * 6. != rest.len() as f64 {
        return Err("invalid ruled profile".into());
    }
    let (a, b) = rest.split_at(*count as usize * 3);
    let ring = |v: &[f64], base: bool| {
        v.as_chunks::<3>().0.iter().map(|p| [p[0], p[1], if base { 0. } else { p[2] }].map(|x| x * 1000.)).collect::<Vec<_>>()
    };
    if a.as_chunks::<3>().0.iter().any(|p| !matches!(p[2], 0. | 1.)) {
        return Err("unsupported ruled edge".into());
    }
    let mut mesh = Mesh::new();
    connect(&mut mesh, &ring(a, true), &ring(b, false));
    Ok(mesh)
}

#[derive(Clone, Copy)]
pub(in crate::convert::gdl) struct Plane(pub P, pub f64);

/// Clip a single convex band. Its two cross sections also contribute to
/// constructing the cut cap, but only the outside ends are solid faces.
fn band(mesh: &mut Mesh, a: [P; 4], b: [P; 4], first: bool, last: bool, limit: Option<Plane>) -> Result<()> {
    let mut section = Vec::new();
    let mut face = |q: [P; 4], draw: bool| {
        let Some(Plane(n, d)) = limit else {
            if draw {
                cap(mesh, &q, false)
            }
            return;
        };
        let mut poly = Vec::new();
        let mut prev = q[3];
        let dist = |p| {
            let v = dot(n, p) - d;
            if v.abs() < EPS { 0. } else { v }
        };
        let mut u = dist(prev);
        for p in q {
            let v = dist(p);
            if u * v < 0. {
                // Starting on the retained side gives identical shared vertices.
                let (x, y, t) = if u < 0. { (prev, p, u / (u - v)) } else { (p, prev, v / (v - u)) };
                let cut = shift(x, t, shift(y, -1., x));
                section.push(cut);
                poly.push(cut);
            }
            if v <= 0. {
                poly.push(p)
            }
            if v == 0. {
                section.push(p)
            }
            prev = p;
            u = v;
        }
        if draw && poly.len() >= 3 {
            cap(mesh, &poly, false)
        }
    };
    face([a[3], a[2], a[1], a[0]], first);
    face(b, last);
    for i in 0..4 {
        let j = (i + 1) % 4;
        face([a[i], a[j], b[j], b[i]], true);
    }
    if let Some(Plane(n, d)) = limit
        && section.len() >= 3
        && a.iter().chain(&b).any(|&p| dot(n, p) > d + EPS)
    {
        let centre = section.iter().fold([0.; 3], |sum, &p| shift(sum, 1. / section.len() as f64, p));
        let x = unit(shift(section[0], -1., centre))?;
        let y = unit(cross(n, x))?;
        let angle = |p| {
            let v = shift(p, -1., centre);
            dot(v, y).atan2(dot(v, x))
        };
        section.sort_by(|&p, &q| angle(p).total_cmp(&angle(q)));
        section.dedup();
        if section.len() >= 3 {
            cap(mesh, &section, false)
        }
    }
    Ok(())
}

/// Bend a simple x-monotone profile around the local y axis. Each facet is
/// tangent to the reference cylinder at the centre of its angle interval.
/// Split also at the outline vertices to retain changes in edge slope.
pub(in crate::convert::gdl) fn bent(sides: usize, args: &[f64], limit: Option<Plane>) -> Result<Mesh> {
    let [n, depth, r, rest @ ..] = args else { return Err("incomplete bent prism".into()) };
    if !(4.0..=256.).contains(n) || n.fract() != 0. || rest.len() != *n as usize * 3 {
        return Err("unsupported bent prism profile".into());
    }
    let (h, r) = (*depth * 1000., *r * 1000.);
    if h.abs() < EPS || r <= EPS || r + h <= EPS {
        return Err("invalid bend radius or thickness".into());
    }
    let mut profile = Vec::new();
    for p in rest.as_chunks::<3>().0 {
        if p[2] < 0. && profile.len() != *n as usize - 1 || p[2].fract() != 0. || !(-1.0..=127.).contains(&p[2]) {
            return Err("unsupported bent prism contour".into());
        }
        profile.push([1000. * p[0], 1000. * p[1]]);
    }
    if profile.first() != profile.last() {
        return Err("unclosed bent prism profile".into());
    }
    let mut xs = profile.iter().map(|p| p[0]).collect::<Vec<_>>();
    xs.sort_by(f64::total_cmp);
    let (lo, hi) = (xs[0], xs[xs.len() - 1]);
    let pitch = std::f64::consts::TAU / sides as f64;
    let step = pitch * r;
    if (hi - lo) / r >= std::f64::consts::TAU || (lo / r).abs() > 1e5 || hi - lo < EPS {
        return Err("invalid bent prism span".into());
    }
    let start = (lo / step - 0.5).ceil() as i32;
    for k in start..start + sides as i32 {
        let x = (f64::from(k) + 0.5) * step;
        if x > hi - EPS {
            break;
        }
        if x > lo + EPS {
            xs.push(x)
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < EPS);
    let mut mesh = Vec::new();
    let at = |x: f64, y: f64, z: f64| {
        let angle = x / r;
        let rho = (r + z) / (angle - (angle / pitch).round() * pitch).cos();
        [rho * angle.sin(), y, rho * angle.cos() - r]
    };
    for (i, pair) in xs.windows(2).enumerate() {
        let mid = (pair[0] + pair[1]) * 0.5;
        let mut crossing = profile.windows(2).filter(|edge| (edge[0][0] > mid) != (edge[1][0] > mid));
        let (Some(left), Some(right), None) = (crossing.next(), crossing.next(), crossing.next()) else {
            return Err("bent contour must have a single span".into());
        };
        let section = |x: f64| {
            let y = |edge: &[[f64; 2]]| {
                let [[a, b], [c, d]] = [edge[0], edge[1]];
                if (x - a).abs() < EPS {
                    b
                } else if (x - c).abs() < EPS {
                    d
                } else {
                    b + (d - b) * (x - a) / (c - a)
                }
            };
            let (u, v) = (y(left), y(right));
            let (p, q) = (u.min(v), u.max(v));
            let (z, w) = (h.min(0.), h.max(0.));
            [at(x, p, z), at(x, q, z), at(x, q, w), at(x, p, w)]
        };
        band(&mut mesh, section(pair[0]), section(pair[1]), i == 0, i + 2 == xs.len(), limit)?;
    }
    mesh.retain(|[a, b, c]| a != b && b != c && a != c);
    Ok(mesh)
}
