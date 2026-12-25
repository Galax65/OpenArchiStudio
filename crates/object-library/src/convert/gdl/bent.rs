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
pub(super) fn bent(sides: usize, depth: f64, radius: f64, rings: &[Vec<[f64; 2]>]) -> Result<Mesh> {
    let (h, r) = (depth, radius);
    if h.abs() < EPS || r <= EPS || r + h <= EPS {
        return Err("invalid bend radius or thickness".into());
    }
    let mut edges = Vec::new();
    for ring in rings {
        edges.extend(ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| [*a, *b]));
    }
    let mut xs = edges.iter().map(|[a, _]| a[0]).collect::<Vec<_>>();
    if edges.len() > 4096 || xs.is_empty() || edges.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err("invalid bent prism outline".into());
    }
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
    let at = |x: f64, y: f64, z: f64| {
        let angle = x / r;
        let rho = (r + z) / (angle - (angle / pitch).round() * pitch).cos();
        [rho * angle.sin(), y, rho * angle.cos() - r]
    };
    // Between two neighbouring places along X the outline is made of whole spans. Each goes from one edge to the next.
    let mut spans: Vec<Vec<[[f64; 2]; 2]>> = Vec::with_capacity(xs.len());
    // The heights at which a face begins or ends at each place, so that the faces on both sides of it share their corners.
    let mut stops: Vec<Vec<f64>> = vec![Vec::new(); xs.len()];
    for (i, pair) in xs.windows(2).enumerate() {
        let mid = (pair[0] + pair[1]) * 0.5;
        let y = |[[a, b], [c, d]]: &[[f64; 2]; 2], x: f64| {
            if (x - a).abs() < EPS {
                *b
            } else if (x - c).abs() < EPS {
                *d
            } else {
                b + (d - b) * (x - a) / (c - a)
            }
        };
        let mut crossing: Vec<_> = edges.iter().filter(|[a, b]| (a[0] > mid) != (b[0] > mid)).collect();
        crossing.sort_by(|a, b| y(a, mid).total_cmp(&y(b, mid)));
        if crossing.len() % 2 != 0 {
            return Err("unclosed bent prism profile".into());
        }
        let own: Vec<_> = crossing.as_chunks::<2>().0.iter().map(|[p, q]| pair_of(pair, |x| [y(p, x), y(q, x)])).collect();
        for span in &own {
            stops[i].extend(span[0]);
            stops[i + 1].extend(span[1]);
        }
        spans.push(own);
    }
    for list in &mut stops {
        list.sort_by(f64::total_cmp);
        list.dedup_by(|a, b| (*a - *b).abs() < EPS);
    }
    let nearest = |k: usize, y: f64| stops[k].iter().copied().min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs())).unwrap_or(y);
    let (z, w) = (h.min(0.), h.max(0.));
    let mut mesh = Vec::new();
    for (i, own) in spans.iter().enumerate() {
        let (xa, xb) = (xs[i], xs[i + 1]);
        for span in own {
            let [a, b] = [0, 1].map(|side| {
                let [from, to] = span[side].map(|y| nearest(i + side, y));
                stops[i + side].iter().copied().filter(|y| (from..=to).contains(y)).collect::<Vec<_>>()
            });
            if a.is_empty() || b.is_empty() {
                return Err("self-crossing bent contour".into());
            }
            let (mut j, mut k) = (0, 0);
            while j + 1 < a.len() || k + 1 < b.len() {
                let share = |list: &[f64], n: usize| (n as f64 + 1.) / list.len() as f64;
                let along = k + 1 == b.len() || j + 1 < a.len() && share(&a, j) <= share(&b, k);
                let (ya, yb) = (a[j], b[k]);
                let next = if along { (xa, a[j + 1]) } else { (xb, b[k + 1]) };
                mesh.push([at(xa, ya, z), at(next.0, next.1, z), at(xb, yb, z)]);
                mesh.push([at(xb, yb, w), at(next.0, next.1, w), at(xa, ya, w)]);
                if along { j += 1 } else { k += 1 }
            }
            let mut face = |[p, q, r, s]: [P; 4]| mesh.extend([[p, q, r], [p, r, s]]);
            let (p, q) = ((a[0], b[0]), (a[a.len() - 1], b[b.len() - 1]));
            face([at(xa, q.0, z), at(xa, q.0, w), at(xb, q.1, w), at(xb, q.1, z)]);
            face([at(xa, p.0, w), at(xa, p.0, z), at(xb, p.1, z), at(xb, p.1, w)]);
        }
    }
    // Where the outline steps along Y, its body ends there.
    for (k, list) in stops.iter().enumerate() {
        let within = |own: Option<&Vec<[[f64; 2]; 2]>>, side: usize, y: f64| {
            own.is_some_and(|own| own.iter().any(|span| span[side][0] < y && y < span[side][1]))
        };
        for pair in list.windows(2) {
            let mid = (pair[0] + pair[1]) * 0.5;
            let before = within(k.checked_sub(1).and_then(|k| spans.get(k)), 1, mid);
            let after = within(spans.get(k), 0, mid);
            let [a, b, c, d] = [(pair[0], z), (pair[1], z), (pair[1], w), (pair[0], w)].map(|(y, z)| at(xs[k], y, z));
            match (before, after) {
                (true, false) => mesh.extend([[a, b, c], [a, c, d]]),
                (false, true) => mesh.extend([[d, c, b], [d, b, a]]),
                _ => {}
            }
        }
    }
    mesh.retain(|[a, b, c]| a != b && b != c && a != c);
    if mesh.len() > 1 << 16 {
        return Err("body limit".into());
    }
    Ok(mesh)
}

/// What `f` gives for either end of a pair.
fn pair_of<T>(pair: &[f64], f: impl Fn(f64) -> T) -> [T; 2] {
    [f(pair[0]), f(pair[1])]
}
