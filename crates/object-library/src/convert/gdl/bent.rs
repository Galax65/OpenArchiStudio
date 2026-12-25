//! A flat plate bent round an axis, as facets in its local frame, in millimetres.
use super::Result;

type P = [f64; 3];
type Mesh = Vec<[P; 3]>;
const EPS: f64 = 1e-8;

/// Whether it bounds a volume: each edge once each way.
pub(super) fn closed(mesh: &Mesh) -> bool {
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

/// Bend a simple x-monotone profile around the local y axis. Each facet is
/// tangent to the reference cylinder at the centre of its angle interval.
/// Split also at the outline vertices to retain changes in edge slope.
pub(super) fn bent(sides: usize, args: &[f64]) -> Result<Mesh> {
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
        let (a, b): ([P; 4], [P; 4]) = (section(pair[0]), section(pair[1]));
        let mut face = |[p, q, r, s]: [P; 4]| mesh.extend([[p, q, r], [p, r, s]]);
        if i == 0 {
            face([a[3], a[2], a[1], a[0]]);
        }
        if i + 2 == xs.len() {
            face(b);
        }
        for k in 0..4 {
            let next = (k + 1) % 4;
            face([a[k], a[next], b[next], b[k]]);
        }
    }
    mesh.retain(|[a, b, c]| a != b && b != c && a != c);
    Ok(mesh)
}
