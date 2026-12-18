//! Vector surfaces for live documents. Work in projected coordinates all
//! the way through clipping so a cropped drawing still contains geometry.
use super::super::Tri;
use super::{Drawing, Face, Id, Look, P2, P3, Prim, Projector, Rgb, Scene, add, cells, cross, dot, mul, sub, unit};
use std::collections::{HashMap, HashSet};

type Corner = [i64; 3];
fn corner(p: P3) -> Corner {
    p.map(|v| (v * 1000.).round() as i64)
}
fn normal(t: &Tri) -> P3 {
    unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])))
}
fn towards(k: &Projector, p: P3) -> P3 {
    k.eye.map_or(k.back, |(_, e)| unit(sub(add(k.target, mul(k.back, e)), p)))
}

#[derive(Default)]
pub(super) struct Curves {
    corners: HashMap<(Id, Corner), Vec<(P3, Rgb)>>,
    omit: HashSet<(usize, Corner, Corner)>,
    pub(super) silhouettes: Vec<(usize, [P3; 2])>,
}

impl Curves {
    pub(super) fn hidden(&self, i: usize, a: P3, b: P3) -> bool {
        let (x, y) = (corner(a), corner(b));
        self.omit.contains(&(i, x.min(y), x.max(y)))
    }
    pub(super) fn new(scene: &Scene, look: &Look, k: &Projector) -> Self {
        let mut out = Self::default();
        // Just two faces meeting along an edge can be tangent. A cap, a
        // change of material and a non-manifold junction stay sharp.
        let mut sides = Vec::new();
        for (i, t) in scene.tris.iter().enumerate() {
            if !t.seen_in(look) {
                continue;
            }
            let p = t.p.map(corner);
            for j in 0..3 {
                let (a, b) = (p[j], p[(j + 1) % 3]);
                if a != b {
                    sides.push((a.min(b), a.max(b), i * 3 + j));
                }
            }
        }
        sides.sort_unstable();
        for group in sides.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            let &[(x, y, j), (_, _, l)] = group else { continue };
            let (i, h) = (j / 3, l / 3);
            let (Some(a), Some(b)) = (scene.tris.get(i), scene.tris.get(h)) else { continue };
            if a.owner != b.owner || a.color != b.color || a.tex != b.tex {
                continue;
            }
            let (n, m) = (normal(&a), normal(&b));
            let cosine = dot(n, m);
            let curve = a.curve.is_some() && a.curve == b.curve;
            // Smooth fine polygonal approximations of round profiles too.
            if cosine > 0.99999999 || cosine < if curve { 0.5 } else { 0.93969 } {
                continue;
            }
            let p = a.p[j % 3];
            let q = a.p[(j + 1) % 3];
            let eye = towards(k, p);
            if dot(n, eye) * dot(m, eye) <= 0. {
                if scene.planes.get(i) == scene.planes.get(h) {
                    out.silhouettes.push((i, [p, q]));
                }
            } else {
                out.omit.insert((i, x, y));
            }
            for v in [x, y] {
                let ns = out.corners.entry((a.owner, v)).or_default();
                for d in [n, m] {
                    if ns.len() < 32 && !ns.iter().any(|&(s, _)| dot(s, d) > 0.99999999) {
                        ns.push((d, a.color));
                    }
                }
            }
        }
        out
    }

    pub(super) fn ink(&self, t: &Tri, joinable: bool, look: &Look, k: &Projector, points: [P3; 3], shaded: bool) -> Ink {
        let mut ink = Ink {
            owner: t.owner,
            edge: t.edge(look, Rgb(0, 0, 0)),
            color: t.surface(look),
            light: [0.; 3],
            alpha: t.alpha(look),
            tex: t.tex,
            joinable,
        };
        if !shaded {
            return ink;
        }
        // A straight-on elevation takes its tone from the surface, even
        // when neither side nor top lighting reaches that face.
        if k.eye.is_none() && k.up[0].abs() + k.up[1].abs() < 1e-8 {
            ink.light = [1.; 3];
            return ink;
        }
        let n = normal(t);
        let sign = if dot(n, towards(k, t.p[0])) < 0. { -1. } else { 1. };
        let normals = t.p.map(|p| {
            let Some(fan) = self.corners.get(&(t.owner, corner(p))) else {
                return n;
            };
            let mut sum = [0.; 3];
            for &(s, c) in fan {
                if c == t.color && dot(s, n) > 0.5 {
                    sum = add(sum, s);
                }
            }
            if dot(n, sum) > 0. { unit(sum) } else { n }
        });
        // Interpolate at new vertices created by the near plane and the cut box.
        let light = |p: P3| {
            let [a, b, c] = t.p;
            let bary = |a, b| dot(cross(sub(a, p), sub(b, p)), n);
            let dir = mul(unit(add(add(mul(normals[0], bary(b, c)), mul(normals[1], bary(c, a))), mul(normals[2], bary(a, b)))), sign);
            let side = dot(dir, unit(k.right)).max(0.);
            ((side * std::f64::consts::SQRT_2).min(1.) + 2. * dir[2].max(0.)).min(2.)
        };
        ink.light = points.map(light);
        ink
    }
}

pub(super) struct Ink {
    owner: Id,
    edge: Rgb,
    color: Rgb,
    light: P3,
    alpha: u8,
    tex: u32,
    joinable: bool,
}

impl Ink {
    fn joins(&self, other: &Self) -> bool {
        (self.owner == other.owner || self.joinable && other.joinable)
            && self.color == other.color
            && self.tex == other.tex
            && self.alpha == other.alpha
    }
    fn color_at(&self, v: f64) -> Rgb {
        let Rgb(r, g, b) = self.color;
        let intensity = f64::from(r.max(g).max(b)) / 255.;
        // Compress bright highlights on upright surfaces. Paper glass takes
        // a light tint rather than the specular highlight of an opaque face.
        let peak = 255. * intensity.powf(0.8);
        let shade = (0.62 - (peak - 210.).max(0.) * 0.001).min(1.);
        let mid = 0.91f64.min(195. / peak.max(1.));
        let luminance = if v <= 1. { shade + (mid - shade) * v } else { mid + (1.115 - mid) * (v - 1.) };
        let alpha = f64::from(self.alpha) / 100.;
        let channel = |c: u8| {
            let base = 255. * (f64::from(c) / 255.).powf(0.8);
            let tint = base * 0.92;
            (base * luminance * (1. - alpha) + tint * alpha).round() as u8
        };
        Rgb(channel(r), channel(g), channel(b))
    }
    // A linear light field in the projected triangle. Bounded vector
    // bands also work in print formats without a gradient primitive.
    fn paint(&self, d: &mut Surfaces, face: &Face, pieces: &mut Vec<Ring>) {
        if pieces.is_empty() {
            return;
        }
        let lo = self.light.into_iter().fold(f64::INFINITY, f64::min);
        let hi = self.light.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let levels = ((hi - lo) * 24.).ceil().clamp(1., 16.) as usize;
        let [a, b, c] = std::array::from_fn(|i| [face.p[i][0], face.p[i][1], self.light[i]]);
        let n = cross(sub(b, a), sub(c, a));
        let sample = |p: P3| a[2] - (n[0] * (p[0] - a[0]) + n[1] * (p[1] - a[1])) / n[2];
        let step = (hi - lo) / levels as f64;
        let base = self.color_at((lo + hi) * 0.5);
        for mut ring in pieces.drain(..) {
            d.add(self.owner, false, &ring, base);
            if levels == 1 {
                continue;
            }
            for i in 1..levels {
                let bound = lo + step * i as f64;
                let (next, r) = split_ring(ring, |p| sample(p) - bound);
                d.add(self.owner, true, &r, self.color_at(bound - step * 0.5));
                ring = next;
                if ring.len() < 3 {
                    break;
                }
            }
            d.add(self.owner, true, &ring, self.color_at(hi - step * 0.5));
        }
    }
}

// Subtract one projected face from a farther polygon. Each cut leaves a
// convex remainder and one outside piece, so there is no paint-order
// assumption for inclined faces or intersecting parts.
type Ring = Vec<P3>;

fn split_ring(ring: Ring, distance: impl Fn(P3) -> f64) -> (Ring, Ring) {
    let mut positive = Vec::new();
    let mut negative = Vec::new();
    let Some(mut a) = ring.last().copied() else { return (positive, negative) };
    let mut x = distance(a);
    for b in ring {
        let y = distance(b);
        if (x < 0.) != (y < 0.) {
            let p = add(a, mul(sub(b, a), x / (x - y)));
            positive.push(p);
            negative.push(p);
        }
        if y >= 0. {
            positive.push(b);
        } else {
            negative.push(b);
        }
        a = b;
        x = y;
    }
    (positive, negative)
}

fn clip_to_page(mut p: Ring, size: P2) -> Ring {
    for i in [0, 1] {
        let extent = if i == 0 { size.0 } else { size.1 };
        if p.iter().any(|q| q[i] < 0.) {
            p = split_ring(p, |q| q[i]).0;
        }
        if p.iter().any(|q| q[i] > extent) {
            p = split_ring(p, |q| extent - q[i]).0;
        }
    }
    p
}

impl Face {
    // Interpenetrating solids have no mesh edge at the change of material.
    // Intersect one triangle with the other plane, then clip to that triangle.
    // Shared mesh edges and coplanar faces belong to the regular edge pass.
    pub(super) fn crossing(&self, other: &Self) -> Option<[P3; 2]> {
        let distances = |a: &Self, b: &Self| a.p.map(|p| dot(b.normal, sub(p, b.p[0])));
        let straddles = |d: [f64; 3]| d.iter().any(|&v| v < -1e-5) && d.iter().any(|&v| v > 1e-5);
        let d = distances(self, other);
        let (a, b, d) = if straddles(d) {
            (self, other, d)
        } else {
            let e = distances(other, self);
            if !straddles(e) {
                return None;
            }
            (other, self, e)
        };
        let mut points = (0..3).filter_map(|i| {
            let j = (i + 1) % 3;
            if (d[i] < 0.) == (d[j] < 0.) {
                return None;
            }
            Some(add(a.p[i], mul(sub(a.p[j], a.p[i]), d[i] / (d[i] - d[j]))))
        });
        let line = [points.next()?, points.next()?];
        let t = b.inside(line, [0., 1.])?;
        let delta = sub(line[1], line[0]);
        ((t[1] - t[0]) * delta[0].hypot(delta[1]) > 1e-4).then(|| t.map(|s| add(line[0], mul(delta, s))))
    }

    fn subtract(&self, mut ring: Ring, out: &mut Vec<Ring>, coincident: bool) {
        let depth = |p| dot(self.normal, sub(self.p[0], p)) + if coincident { 1e-6 } else { -1e-6 };
        if ring.iter().all(|&p| depth(p) <= 0.) {
            out.push(ring);
            return;
        }
        let sign = cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0]))[2].signum();
        let side = |j: usize, p: P3| sign * cross(sub(self.p[(j + 1) % 3], self.p[j]), sub(p, self.p[j]))[2];
        if (0..3).any(|j| ring.iter().all(|&p| side(j, p) <= 1e-8)) {
            out.push(ring);
            return;
        }
        for j in 0..4 {
            let (inside, outside) = split_ring(ring, |p| if j == 3 { depth(p) } else { side(j, p) });
            if outside.len() >= 3 {
                out.push(outside);
            }
            if inside.len() < 3 {
                return;
            }
            ring = inside;
        }
    }
}

// Paint all visible pieces of one surface in a single non-zero path.
// Antialiasing separate paths leaves white seams along triangulation edges.
#[derive(Default)]
struct Surfaces {
    groups: std::collections::BTreeMap<(Id, bool, [u8; 3]), Vec<Vec<(f32, f32)>>>,
}
impl Surfaces {
    fn add(&mut self, owner: Id, band: bool, r: &[P3], Rgb(r0, g, b): Rgb) {
        if r.len() < 3 {
            return;
        }
        let area = r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>();
        if area.abs() < 0.0001 {
            return;
        }
        let mut ring: Vec<_> = r.iter().map(|p| (p[0] as f32, p[1] as f32)).collect();
        if area < 0. {
            ring.reverse();
        }
        self.groups.entry((owner, band, [r0, g, b])).or_default().push(ring);
    }
    fn draw(self, d: &mut Drawing) {
        for ((owner, _, [r, g, b]), rings) in self.groups {
            d.own(Some(owner));
            d.push(Prim::Fill { rings, color: Rgb(r, g, b) });
        }
    }
}

pub(super) fn paint_faces(
    d: &mut Drawing,
    faces: &[Face],
    bins: &[Vec<usize>],
    inks: &[Ink],
    size: P2,
    shaded: bool,
) -> Vec<(Id, Rgb, [P3; 2])> {
    let mut contacts = Vec::new();
    let mut surfaces = Surfaces::default();
    let mut seen = vec![usize::MAX; faces.len()];
    let mut pieces = Vec::new();
    let mut next = Vec::new();
    let mut candidates = Vec::new();
    for (i, f) in faces.iter().enumerate() {
        let points = clip_to_page(f.p.to_vec(), size);
        if points.len() < 3 {
            continue;
        }
        let low = |j: usize| f.p.iter().map(|p| p[j]).fold(f64::INFINITY, f64::min);
        let high = |j: usize| f.p.iter().map(|p| p[j]).fold(f64::NEG_INFINITY, f64::max);
        let (x0, y0, z0, x1, y1, z1) = (low(0), low(1), low(2), high(0), high(1), high(2));
        candidates.clear();
        for cell in cells(f.p, size) {
            for &j in &bins[cell] {
                if i == j || (!shaded && j < i) || seen[j] == i {
                    continue;
                }
                seen[j] = i;
                let other = &faces[j].p;
                if other.iter().all(|p| p[2] < z0 - 1e-6)
                    || other.iter().all(|p| p[0] <= x0)
                    || other.iter().all(|p| p[0] >= x1)
                    || other.iter().all(|p| p[1] <= y0)
                    || other.iter().all(|p| p[1] >= y1)
                {
                    continue;
                }
                if j > i
                    && inks[i].owner != inks[j].owner
                    && !inks[i].joins(&inks[j])
                    && !other.iter().all(|p| p[2] > z1 + 1e-6)
                    && let Some(segment) = f.crossing(&faces[j])
                {
                    contacts.push((inks[i].owner, inks[i].edge, segment));
                }
                if !shaded {
                    continue;
                }
                // Two separation tests in depth avoid slicing a front face
                // by the infinite extension of triangles entirely behind it.
                let bias = if j < i { -1e-6 } else { 1e-6 };
                if other.iter().all(|&p| dot(f.normal, sub(p, f.p[0])) <= bias)
                    || f.p.iter().all(|&p| dot(faces[j].normal, sub(other[0], p)) <= bias)
                {
                    continue;
                }
                candidates.push(j);
            }
        }
        if !shaded {
            continue;
        }
        // Large nearby occluders usually eliminate the face immediately.
        candidates.sort_unstable_by(|&a, &b| {
            let depth = |j: usize| faces[j].p.iter().map(|p| p[2]).sum::<f64>();
            depth(b).total_cmp(&depth(a))
        });
        pieces.clear();
        pieces.push(points);
        for &j in &candidates {
            next.clear();
            for ring in pieces.drain(..) {
                faces[j].subtract(ring, &mut next, j < i);
            }
            std::mem::swap(&mut pieces, &mut next);
            if pieces.is_empty() {
                break;
            }
            if pieces.len() > 4096 {
                // Preserve a bounded export for pathological coplanar meshes.
                d.notes.push("Surface fragmentation limit exceeded in a 3D document".into());
                pieces.clear();
                break;
            }
        }
        inks[i].paint(&mut surfaces, f, &mut pieces);
    }
    surfaces.draw(d);
    contacts
}

// An edge may only be covered along part of its length (a T junction).
// Collect the intervals occupied on either side in the same plane. Requiring
// one participant to be the edge owner keeps a column's footprint on a floor.
#[derive(Default)]
pub(super) struct Joins {
    spans: Vec<(usize, [f64; 2], bool)>,
}

impl Joins {
    pub(super) fn collect(&mut self, j: usize, f: &Face, [a, b]: [P3; 2], range: [f64; 2]) {
        if [a, b].iter().any(|&p| dot(f.normal, sub(f.p[0], p)).abs() > 0.002) {
            return;
        }
        let Some(t) = f.inside([a, b], range) else { return };
        let along = sub(b, a);
        let side = f.p.map(|p| cross(along, sub(p, a))[2]);
        if side.iter().any(|&d| d > 1e-7) {
            self.spans.push((j, t, true));
        }
        if side.iter().any(|&d| d < -1e-7) {
            self.spans.push((j, t, false));
        }
    }
    pub(super) fn hide(&mut self, owner: Id, faces: &[Face], inks: &[Ink], hidden: &mut Vec<[f64; 2]>) {
        for &(i, [a, b], left) in self.spans.iter().filter(|(i, _, _)| inks[*i].owner == owner) {
            for &(j, [p, q], right) in &self.spans {
                let (x, y) = (a.max(p), b.min(q));
                if left == right || x >= y || !inks[i].joins(&inks[j]) {
                    continue;
                }
                let plane = sub(faces[i].normal, faces[j].normal);
                if dot(plane, plane) > 1e-10 * dot(faces[i].normal, faces[i].normal) {
                    continue;
                }
                hidden.push([x, y]);
            }
        }
        self.spans.clear();
    }
}
