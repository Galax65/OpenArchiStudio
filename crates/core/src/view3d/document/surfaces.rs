//! Vector surfaces for live documents. Work in projected coordinates all
//! the way through clipping so a cropped drawing still contains geometry.
use super::super::{FLUSH, Tri};
use super::{Drawing, Face, Id, Look, P2, P3, Prim, Projector, Rgb, Scene, add, cells, cross, dot, mul, sub, unit};
use std::collections::HashMap;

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
    samples: HashMap<[u8; 3], Vec<super::LightSample>>,
    corners: HashMap<(Id, Corner), Vec<(P3, Rgb)>>,
    pub(super) edges: Vec<(usize, [P3; 2])>,
}

impl Curves {
    pub(super) fn new(scene: &Scene, look: &Look, k: &Projector, samples: &[super::LightSample]) -> Self {
        let mut out = Self::default();
        for &s in samples {
            out.samples.entry(s.base).or_default().push(s);
        }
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
                    sides.push((a.min(b), a.max(b), t.owner, i * 3 + j));
                }
            }
        }
        sides.sort_unstable();
        // A diagonal of a cover can be the rim of a different solid.
        // Keep each candidate until its own visibility and join are known.
        for group in sides.chunk_by(|x, y| (x.0, x.1, x.2) == (y.0, y.1, y.2)) {
            let (x, y, _, j) = group[0];
            let i = j / 3;
            let Some(a) = scene.tris.get(i) else { continue };
            let edge = (i, [a.p[j % 3], a.p[(j + 1) % 3]]);
            let &[_, (_, _, _, l)] = group else {
                out.edges.push(edge);
                continue;
            };
            let h = l / 3;
            let Some(b) = scene.tris.get(h) else { continue };
            let same = scene.planes.get(i) == scene.planes.get(h) && a.tex == b.tex;
            if a.tex != b.tex {
                out.edges.push(edge);
                continue;
            }
            let (n, m) = (normal(&a), normal(&b));
            let cosine = dot(n, m);
            let curve = a.curve.is_some() && a.curve == b.curve;
            // Smooth fine polygonal approximations of round profiles too.
            if cosine > 0.99999999 || cosine < if curve { 0.5 } else { 0.93969 } {
                if !same {
                    out.edges.push(edge);
                }
                continue;
            }
            let p = a.p[j % 3];
            let eye = towards(k, p);
            // A facet viewed exactly edge-on has two candidate edges.
            // Keep both and let the visible faces clip the rear one.
            // The sign of a rounding residual must not pick the silhouette.
            let (left, right) = (dot(n, eye), dot(m, eye));
            if left * right <= 0. || left.abs().min(right.abs()) < 1e-9 {
                out.edges.push(edge);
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
        out.edges.sort_by_key(|e| e.0);
        out
    }

    pub(super) fn ink(&self, t: &Tri, joinable: bool, look: &Look, k: &Projector, points: [P3; 3], shaded: bool) -> Ink {
        let mut ink = Ink {
            owner: t.owner,
            edge: t.edge(look, Rgb(0, 0, 0)),
            color: t.surface(look),
            light: [0.; 3],
            unlit: false,
            alpha: t.alpha(look),
            tex: t.tex,
            domain: super::super::junction(look, t.owner, joinable),
            pane: t.pane(),
        };
        if !shaded {
            return ink;
        }
        let n = normal(t);
        let sign = if dot(n, towards(k, t.p[0])) < 0. { -1. } else { 1. };
        let fans = t.p.map(|p| self.corners.get(&(t.owner, corner(p))));
        // Use the same world direction as cast shadows. A material on
        // a particular side of a cabinet must keep its tone as we orbit it.
        let sun = look.sun.direction();
        // Roll off the direct term for near-white materials before combining
        // the channels. Keep one gain for the whole face to preserve its hue.
        let Rgb(r, g, b) = ink.color;
        let white = (f64::from(r.min(g).min(b)) / 255. - 0.8).max(0.) * 5.;
        let diffuse = 0.57 - 0.23 * white;
        let response = self.samples.get(&[r, g, b]);
        let calibrated = response.is_some_and(|samples| samples.len() > 2) && n[2].abs() < 1e-8 && fans.iter().any(Option::is_some);
        let base = |cos: f64, up: f64| AMBIENT + diffuse * cos.max(0.) + 0.065 * up;
        let light = |dir: P3| {
            let cos = dot(dir, sun);
            let sky = dir[2].max(0.);
            let fallback = base(cos, sky);
            let Some(samples) = response else { return fallback };
            // A sequence of measured adjacent sides resolves a steep light
            // gradient. Interpolate between the bracketing directions only.
            if sky < 1e-8 && samples.len() > 2 {
                let mut low: Option<&super::LightSample> = None;
                let mut high: Option<&super::LightSample> = None;
                for s in samples.iter().filter(|s| !s.up) {
                    if calibrated && (s.incidence - cos).abs() <= 0.000005 {
                        return s.gain;
                    }
                    if s.incidence <= cos && low.is_none_or(|a| a.incidence < s.incidence) {
                        low = Some(s);
                    }
                    if s.incidence > cos && high.is_none_or(|a| a.incidence > s.incidence) {
                        high = Some(s);
                    }
                }
                if let (Some(a), Some(b)) = (low, high) {
                    let span = b.incidence - a.incidence;
                    // A missing sample between two shaded facets must not
                    // fall through to the direct-light curve.
                    if span < 0.16 || (calibrated && b.incidence <= 0.) {
                        return a.gain + (b.gain - a.gain) * (cos - a.incidence) / span;
                    }
                }
            }
            // Blend only the residual around measured incidence angles.
            // Rotating the sun or the surface evaluates the response anew.
            let (mut correction, mut weight) = (0., 0.);
            for s in samples {
                let up = if s.up { 1. } else { 0. };
                let distance = (cos - s.incidence).hypot(sky - up);
                let w = (1. - distance / 0.4).max(0.).powi(3);
                weight += w;
                correction += w * (s.gain - base(s.incidence, up));
            }
            fallback + correction / weight.max(1.)
        };
        // For a calibrated curved side, evaluate the actual neighbouring
        // facets first. An interpolated normal can match an unrelated
        // planar sample of the same colour. Interpolate the light across
        // each facet instead, sharing one value at each smooth corner.
        let corners = fans.map(|fan| {
            let Some(fan) = fan else { return light(mul(n, sign)) };
            let mut sum = [0.; 3];
            let mut gain = 0.;
            let mut count = 0;
            for &(s, c) in fan {
                if c != t.color || dot(s, n) <= 0.5 {
                    continue;
                }
                if calibrated {
                    gain += light(mul(s, sign));
                    count += 1;
                } else {
                    sum = add(sum, s);
                }
            }
            if count > 0 { gain / f64::from(count) } else { light(mul(if dot(n, sum) > 0. { unit(sum) } else { n }, sign)) }
        });
        // Vertices introduced by clipping must stay on the original
        // triangle's light field, including along a shared side.
        ink.light = if points == t.p {
            corners
        } else {
            let [a, b, c] = t.p;
            let area = dot(cross(sub(b, a), sub(c, a)), n);
            points.map(|p| {
                let u = dot(cross(sub(b, p), sub(c, p)), n) / area;
                let v = dot(cross(sub(c, p), sub(a, p)), n) / area;
                corners[0] * u + corners[1] * v + corners[2] * (1. - u - v)
            })
        };
        ink
    }
}

pub(super) struct Ink {
    owner: Id,
    edge: Rgb,
    color: Rgb,
    light: P3,
    unlit: bool,
    alpha: u8,
    tex: u32,
    domain: (Id, u32),
    pane: u32,
}

// Ambient floor in display space, also used in cast shadows.
const AMBIENT: f64 = 0.61;

impl Ink {
    pub(super) fn cap(t: &super::super::CapTri, filled: bool) -> Self {
        Self {
            owner: t.owner,
            edge: Rgb(0, 0, 0),
            color: if filled { t.color } else { Rgb(255, 255, 255) },
            light: [1.; 3],
            unlit: true,
            alpha: 0,
            tex: 0,
            domain: (t.owner, 0),
            pane: 0,
        }
    }
    pub(super) fn surface_colour(&mut self) {
        self.unlit = true;
        self.light = [1.; 3];
    }
    pub(super) fn opaque(&mut self) {
        self.alpha = 0;
    }
    pub(super) fn transparent(&self) -> bool {
        self.alpha > 0
    }
    fn joins(&self, other: &Self) -> bool {
        self.domain == other.domain && self.pane == other.pane && self.tex == other.tex && self.alpha == other.alpha
    }
    fn color_at(&self, v: f64, shadow: f64) -> Rgb {
        let Rgb(r, g, b) = self.color;
        if self.unlit {
            let channel = |c: u8| (f64::from(c) * (1. - shadow)).round() as u8;
            return Rgb(channel(r), channel(g), channel(b));
        }
        // Only a surface facing the sun receives a shadow. Preserve the
        // ambient term at grazing angles and at maximum shadow strength.
        let luminance = v - (v * shadow).min((v - AMBIENT).max(0.));
        let alpha = f64::from(self.alpha) / 100.;
        let channel = |c: u8| {
            let base = 255. * (f64::from(c) / 255.).powf(0.8);
            let tint = base * 0.87;
            (base * luminance * (1. - alpha) + tint * alpha).round() as u8
        };
        Rgb(channel(r), channel(g), channel(b))
    }
    // A linear light field in the projected triangle. Bounded vector
    // bands also work in print formats without a gradient primitive.
    fn paint(&self, d: &mut Surfaces, face: &Face, pieces: &mut Vec<Ring>, shadow: f64) {
        if pieces.is_empty() {
            return;
        }
        let lo = self.light.into_iter().fold(f64::INFINITY, f64::min);
        let hi = self.light.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let levels = ((hi - lo) * 125.).ceil().clamp(1., 16.) as usize;
        let [a, b, c] = std::array::from_fn(|i| [face.p[i][0], face.p[i][1], self.light[i]]);
        let n = cross(sub(b, a), sub(c, a));
        let sample = |p: P3| a[2] - (n[0] * (p[0] - a[0]) + n[1] * (p[1] - a[1])) / n[2];
        let step = (hi - lo) / levels as f64;
        // Two separate fills can expose the paper along a perfectly
        // coincident edge. Underpaint each visible piece in the distinct
        // colours at its corners. Neighbours then share a non-zero path
        // across the edge, including where the visible gradient is flat.
        // Never dilate the silhouette or cross a cut or a cast shadow.
        let mut coats = [self.color_at(lo, shadow); 3];
        let mut count = 1;
        if hi > lo && !self.unlit {
            for v in self.light {
                let color = self.color_at(v, shadow);
                if !coats[..count].contains(&color) {
                    coats[count] = color;
                    count += 1;
                }
            }
        }
        let mid = self.color_at((lo + hi) * 0.5, shadow);
        for mut ring in pieces.drain(..) {
            for &color in &coats[..count] {
                d.add(self.owner, false, &ring, color);
            }
            if levels == 1 {
                if count > 1 {
                    d.add(self.owner, true, &ring, mid);
                }
                continue;
            }
            for i in 1..levels {
                let bound = lo + step * i as f64;
                let (next, r) = split_ring(ring, |p| sample(p) - bound);
                d.add(self.owner, true, &r, self.color_at(bound - step * 0.5, shadow));
                ring = next;
                if ring.len() < 3 {
                    break;
                }
            }
            d.add(self.owner, true, &ring, self.color_at(hi - step * 0.5, shadow));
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

// Work on smaller convex portions of a large face when many fine
// details project in front of it. One small object must not split the
// uncovered half of a wall into thousands of slivers. The final fill
// regroups the pieces, so the splits never add outline edges.
fn portions(points: Ring, candidates: &[usize], faces: &[Face], depth: u8, paint: &mut impl FnMut(Ring, &[usize])) {
    if candidates.len() < 128 || depth == 0 {
        return paint(points, candidates);
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &points {
        for j in 0..2 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(p[j]);
        }
    }
    let a = usize::from(hi[1] - lo[1] > hi[0] - lo[0]);
    if hi[a] - lo[a] < 1. {
        return paint(points, candidates);
    }
    let mid = (lo[a] + hi[a]) * 0.5;
    let (right, left) = split_ring(points, |p| p[a] - mid);
    for (ring, sign) in [(left, -1.), (right, 1.)] {
        if ring.len() < 3 {
            continue;
        }
        let near: Vec<_> = candidates.iter().copied().filter(|&j| faces[j].p.iter().any(|p| (p[a] - mid) * sign > 0.)).collect();
        portions(ring, &near, faces, depth - 1, paint);
    }
}

fn extent(r: &[P3]) -> [P3; 2] {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in r {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    [lo, hi]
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
    pub(super) fn crossing(&self, other: &Self, join: bool) -> Option<[P3; 2]> {
        let distances = |a: &Self, b: &Self| a.p.map(|p| dot(b.normal, sub(p, b.p[0])));
        let d = distances(self, other);
        let e = distances(other, self);
        // A seam can be visible only if each face emerges in front of the
        // other. A vertical end underneath a flush worktop fails this test.
        let threshold = |face: &Self| if join { face.flush } else { FLUSH };
        if !d.iter().any(|&v| v > threshold(other)) || !e.iter().any(|&v| v > threshold(self)) {
            return None;
        }
        // At a shallow overlap both mesh edges may already be hidden.
        // Match the depth test in covers() on the obscured side only.
        // Both exposed sides must still extend beyond the flush tolerance.
        let obscured = |d: [f64; 3]| d.iter().any(|&v| v < -super::OCCLUSION_DEPTH);
        let (a, b, d) = if obscured(d) {
            (self, other, d)
        } else {
            if !obscured(e) {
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

    fn subtract(&self, mut ring: Ring, out: &mut Vec<Ring>, bias: f64) -> Option<Ring> {
        // Most fragments no longer meet this occluder. Reject them
        // before cutting by its three infinite edge lines.
        let [lo, hi] = extent(&ring);
        if (0..2).any(|i| self.p.iter().all(|p| p[i] <= lo[i]) || self.p.iter().all(|p| p[i] >= hi[i])) {
            out.push(ring);
            return None;
        }
        let depth = |p| dot(self.normal, sub(self.p[0], p)) + bias;
        if ring.iter().all(|&p| depth(p) <= 0.) {
            out.push(ring);
            return None;
        }
        let sign = cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0]))[2].signum();
        let side = |j: usize, p: P3| sign * cross(sub(self.p[(j + 1) % 3], self.p[j]), sub(p, self.p[j]))[2];
        if (0..3).any(|j| ring.iter().all(|&p| side(j, p) <= 1e-8)) {
            out.push(ring);
            return None;
        }
        for j in 0..4 {
            let (inside, outside) = split_ring(ring, |p| if j == 3 { depth(p) } else { side(j, p) });
            if outside.len() >= 3 {
                out.push(outside);
            }
            if inside.len() < 3 {
                return None;
            }
            ring = inside;
        }
        Some(ring)
    }
}

type Outline = Vec<(f32, f32)>;

// Paint all visible pieces of one surface in a single non-zero path.
// Antialiasing separate paths leaves white seams along triangulation edges.
#[derive(Default)]
struct Surfaces {
    groups: std::collections::BTreeMap<(Id, bool, [u8; 3]), Vec<Outline>>,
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
            d.push(Prim::Fill { alpha: 255, rings, color: Rgb(r, g, b) });
        }
    }
}

/// Clip only the visible side of the receiver. A point already in shadow
/// is removed from subsequent intersections, even under several casters.
#[derive(Default)]
struct Cast {
    fill: Surfaces,
    edges: Vec<(Id, [(f32, f32); 2])>,
    ids: Vec<usize>,
    lit: Vec<Ring>,
    next: Vec<Ring>,
    shade: Vec<Ring>,
}
impl Cast {
    fn receive(&mut self, map: &super::sun::Map, k: &Projector, face: &Face, pieces: &[Ring], ink: &Ink, shaded: bool) -> bool {
        if pieces.is_empty() {
            return true;
        }
        // A back-facing receiver has no direct light. Otherwise the face
        // on the far side of the solid would shadow the entire elevation.
        let [a, b, c] = face.p.map(|p| super::sun::unproject(k, p));
        let n = cross(sub(b, a), sub(c, a));
        if dot(n, towards(k, a)) * dot(n, map.direction()) <= 0. {
            return true;
        }
        let light = |p| map.project(super::sun::unproject(k, p));
        let camera = |p| {
            let (x, y, z) = k.at(map.world(p));
            [x, y, z]
        };
        let Some(receiver) = Face::new(face.p.map(light)) else {
            return true;
        };
        self.shade.clear();
        self.lit.clear();
        self.lit.extend(pieces.iter().map(|r| r.iter().copied().map(light).collect()));
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for r in &self.lit {
            let [a, b] = extent(r);
            for j in 0..3 {
                lo[j] = lo[j].min(a[j]);
                hi[j] = hi[j].max(b[j]);
            }
        }
        map.candidates(&[lo, hi], &mut self.ids);
        self.ids.retain(|&i| {
            let other = &map.faces[i];
            !other.p.iter().all(|&q| dot(receiver.normal, sub(q, receiver.p[0])) <= 0.01)
                && !receiver.p.iter().all(|&p| dot(other.normal, sub(other.p[0], p)) <= 0.01)
        });
        if self.ids.is_empty() {
            return true;
        }
        for &i in &self.ids {
            self.next.clear();
            for ring in self.lit.drain(..) {
                let Some(shadow) = map.faces[i].subtract(ring, &mut self.next, -0.01) else {
                    continue;
                };
                if map.settings.contours {
                    for (&a, &b) in shadow.iter().zip(shadow.iter().cycle().skip(1)) {
                        let [x, y, _] = sub(b, a);
                        let len = x.hypot(y);
                        if len < 0.01 {
                            continue;
                        }
                        let mid = mul(add(a, b), 0.5);
                        let mut delta = mul([-y, x, 0.], 0.025 / len);
                        delta[2] = -dot(delta, receiver.normal);
                        // Ignore boundaries created by the triangulation or clipping.
                        if map.occluded(map.world(add(mid, delta))) != map.occluded(map.world(sub(mid, delta))) {
                            self.edges.push((
                                ink.owner,
                                [a, b].map(|p| {
                                    let [x, y, _] = camera(p);
                                    (x as f32, y as f32)
                                }),
                            ));
                        }
                    }
                }
                self.shade.push(shadow.into_iter().map(camera).collect());
            }
            std::mem::swap(&mut self.lit, &mut self.next);
            if self.lit.is_empty() {
                break;
            }
            if self.lit.len() > 4096 || self.shade.len() > 16384 {
                return false;
            }
        }
        let shadow = f64::from(map.settings.strength) / 100.;
        if shaded {
            ink.paint(&mut self.fill, face, &mut self.shade, shadow);
        } else {
            let g = (255. * (1. - shadow)).round() as u8;
            for ring in &self.shade {
                self.fill.add(ink.owner, false, ring, Rgb(g, g, g));
            }
        }
        true
    }
    fn draw(self, d: &mut Drawing) {
        self.fill.draw(d);
        for (owner, pts) in self.edges {
            d.own(Some(owner));
            d.push(Prim::Line {
                pts: pts.to_vec(),
                width: 0.1 * crate::sheet::DENSITY as f32,
                color: Rgb(0, 0, 0),
                dash: None,
                closed: false,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_faces(
    d: &mut Drawing,
    faces: &[Face],
    bins: &[Vec<usize>],
    inks: &[Ink],
    size: P2,
    shaded: bool,
    k: &Projector,
    scene: &Scene,
    look: &Look,
) -> Vec<(Id, Rgb, [P3; 2])> {
    let sun = super::sun::Map::new(scene, look, k, &|| false);
    let paint = shaded || sun.is_some();
    let mut cast = Cast::default();
    let mut contacts = Vec::new();
    let mut surfaces = Surfaces::default();
    let mut seen = vec![usize::MAX; faces.len()];
    let areas: Vec<_> = faces.iter().map(|f| cross(sub(f.p[1], f.p[0]), sub(f.p[2], f.p[0]))[2].abs()).collect();
    let mut pieces = Vec::new();
    let mut next = Vec::new();
    let mut candidates = Vec::new();
    // Fully transparent faces still participate in coplanar joins.
    // They neither paint nor occlude nor generate intersection contours.
    for (i, f) in faces.iter().enumerate() {
        if inks[i].alpha >= 100 {
            continue;
        }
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
                if i == j || (!paint && j < i) || seen[j] == i || inks[j].alpha >= 100 {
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
                    && !other.iter().all(|p| p[2] > z1 + 1e-6)
                    && let Some(segment) = f.crossing(&faces[j], inks[i].joins(&inks[j]))
                {
                    contacts.push((inks[i].owner, inks[i].edge, segment));
                }
                if !paint {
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
        if !paint {
            continue;
        }
        // Subtract broad occluders before the small details they
        // hide. The depth test and coplanar winner use the original IDs.
        candidates.sort_unstable_by(|&a, &b| areas[b].total_cmp(&areas[a]).then(a.cmp(&b)));
        portions(points, &candidates, faces, 7, &mut |part, near| {
            pieces.clear();
            pieces.push(part);
            for &j in near {
                next.clear();
                for ring in pieces.drain(..) {
                    let _ = faces[j].subtract(ring, &mut next, if j < i { 1e-6 } else { -1e-6 });
                }
                std::mem::swap(&mut pieces, &mut next);
                if pieces.is_empty() {
                    return;
                }
                if pieces.len() > 4096 {
                    d.notes.push("Surface fragmentation limit exceeded in a 3D document".into());
                    return;
                }
            }
            if let Some(map) = &sun
                && !cast.receive(map, k, f, &pieces, &inks[i], shaded)
            {
                d.notes.push("Shadow fragmentation limit exceeded in a 3D document".into());
            }
            if shaded {
                inks[i].paint(&mut surfaces, f, &mut pieces, 0.);
            }
        });
    }
    surfaces.draw(d);
    if sun.is_some() {
        cast.draw(d);
    }
    contacts
}

// An edge may only be covered along part of its length (a T junction).
// Collect the intervals occupied on either side in the same plane. Requiring
// one participant to be the edge owner keeps a column's footprint on a floor.
pub(super) struct Joins<'a> {
    faces: &'a [Face],
    inks: &'a [Ink],
    bins: &'a [Vec<usize>],
    size: P2,
    micron: f64,
    back: HashMap<Id, f64>,
    spans: Vec<(usize, [f64; 2], usize, f64)>,
    cuts: Vec<f64>,
}

impl<'a> Joins<'a> {
    pub(super) fn new(faces: &'a [Face], inks: &'a [Ink], bins: &'a [Vec<usize>], size: P2, micron: f64) -> Self {
        let mut back = HashMap::<Id, f64>::new();
        if micron > 0. {
            for (f, ink) in faces.iter().zip(inks) {
                let z = back.entry(ink.owner).or_insert(f64::INFINITY);
                for p in f.p {
                    *z = z.min(p[2]);
                }
            }
        }
        Self { faces, inks, bins, size, micron, back, spans: Vec::new(), cuts: Vec::new() }
    }

    // Two nearly flush ends can still frame a line behind them. Only
    // retain it where the gap is open through both parts and the next
    // visible surfaces form a real boundary. A backing panel closing
    // the joint, or an uninterrupted surface behind it, has no contour.
    fn reveals_edge(&self, i: usize, j: usize, p: P3, along: P3) -> bool {
        let pair = [&self.inks[i], &self.inks[j]];
        if self.micron <= 0. || pair[0].owner == pair[1].owner || self.faces[j].inside_with_margin([p, p], [0., 1.], self.micron).is_some()
        {
            return false;
        }
        let back = pair.iter().filter_map(|ink| self.back.get(&ink.owner)).copied().fold(p[2], f64::min);
        for bin in cells([p], self.size) {
            for &k in &self.bins[bin] {
                let f = &self.faces[k];
                let z = p[2] + dot(f.normal, sub(f.p[0], p));
                if self.inks[k].alpha < 100
                    && z < p[2] - FLUSH
                    && z > back + FLUSH
                    && pair[0].joins(&self.inks[k])
                    && f.inside([p, p], [0., 1.]).is_some()
                {
                    return false;
                }
            }
        }
        let across = mul(unit([-along[1], along[0], 0.]), FLUSH * 1000. * self.micron);
        let behind = |q| {
            let mut nearest = None;
            let mut depth = f64::NEG_INFINITY;
            for bin in cells([q], self.size) {
                for &k in &self.bins[bin] {
                    let f = &self.faces[k];
                    if f.forward != self.faces[i].forward || self.inks[k].transparent() {
                        continue;
                    }
                    let z = p[2] + dot(f.normal, sub(f.p[0], p));
                    if z <= back + FLUSH && z > depth && f.inside([q, q], [0., 1.]).is_some() {
                        nearest = Some(k);
                        depth = z;
                    }
                }
            }
            nearest.map(|k| (k, depth))
        };
        match (behind(sub(p, across)), behind(add(p, across))) {
            (Some((a, z)), Some((b, w))) => (z - w).abs() > FLUSH || !self.inks[a].joins(&self.inks[b]),
            (None, None) => false,
            _ => true,
        }
    }

    pub(super) fn collect(&mut self, j: usize, group: u32, [a, b]: [P3; 2], range: [f64; 2], margin: f64) {
        let f = &self.faces[j];
        // An independent library part can occlude a seam but cannot
        // supply a continuation of its plane across a material joint.
        let depth = if group != 0 && group == self.inks[j].domain.1 { f.flush } else { FLUSH };
        if [a, b].iter().any(|&p| dot(f.normal, sub(f.p[0], p)).abs() > depth) {
            return;
        }
        let Some(t) = f.inside_with_margin([a, b], range, margin) else { return };
        let along = sub(b, a);
        // A point a rounding unit across the line is not a second face.
        // The signed cross product has units of area, so scale its bound
        // with the projected edge length.
        let band = 1e-7 + margin * along[0].hypot(along[1]);
        let side = f.p.map(|p| cross(along, sub(p, a))[2]);
        let slope = along[1] * f.normal[0] - along[0] * f.normal[1];
        self.cuts.extend(t);
        if side.iter().any(|&d| d > band) {
            self.spans.push((j, t, 0, slope));
        }
        if side.iter().any(|&d| d < -band) {
            self.spans.push((j, t, 1, -slope));
        }
    }
    pub(super) fn hide(&mut self, owner: Id, [a, b]: [P3; 2], hidden: &mut Vec<[f64; 2]>) {
        let (faces, inks) = (self.faces, self.inks);
        // Only the two frontmost faces matter. At an inside corner of a
        // shelf, its end is coplanar with the upright behind the corner,
        // but the visible shelf and upright form a crease. Compare the
        // depth derivatives normal to the projected edge on both sides.
        self.cuts.sort_unstable_by(f64::total_cmp);
        self.cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
        for pair in self.cuts.windows(2) {
            let mid = (pair[0] + pair[1]) * 0.5;
            let mut front: [Option<(usize, f64)>; 2] = [None, None];
            for &(i, [lo, hi], side, slope) in &self.spans {
                if lo <= mid
                    && mid <= hi
                    && front[side]
                        .is_none_or(|(j, best)| slope > best || (slope == best && inks[i].owner == owner && inks[j].owner != owner))
                {
                    front[side] = Some((i, slope));
                }
            }
            // A shelf end pressed against a panel faces the other way
            // and still has a perimeter. A flush join faces the same way.
            let Some((side, i)) = front
                .iter()
                .enumerate()
                .find_map(|(side, &f)| {
                    let (i, _) = f?;
                    (inks[i].owner == owner).then_some((side, i))
                })
                .or_else(|| {
                    // A third edge ending exactly under a continuous face
                    // belongs to neither of the frontmost triangles.
                    let (i, _) = front[0]?;
                    let (j, _) = front[1]?;
                    (inks[i].joins(&inks[j])
                        && self
                            .spans
                            .iter()
                            .any(|&(k, [lo, hi], _, _)| lo <= mid && mid <= hi && inks[k].owner == owner && inks[k].joins(&inks[i])))
                    .then_some((0, i))
                })
            else {
                continue;
            };
            let matches_plane = |j: usize| {
                if self.micron > 0. && inks[i].domain.1 != 0 && inks[i].domain == inks[j].domain {
                    return super::super::same_orientation(faces[i].plane, faces[j].plane);
                }
                let plane = sub(faces[i].normal, faces[j].normal);
                dot(plane, plane) <= 1e-10 * dot(faces[i].normal, faces[i].normal)
            };
            let across = front[1 - side];
            if across.is_some_and(|(j, _)| !matches_plane(j)) {
                continue;
            }
            // Several faces can tie for the front plane. At a cross
            // junction a continuing panel can share it with another end.
            // If both parts terminate together instead, their opposed
            // sides touch and the shared segment is inside the assembly.
            if self.spans.iter().any(|&(j, [lo, hi], s, _)| {
                let contact = if across.is_some() {
                    s != side && faces[i].forward == faces[j].forward
                } else {
                    s == side && inks[j].owner != owner && faces[i].forward != faces[j].forward
                };
                contact
                    && lo <= mid
                    && mid <= hi
                    && matches_plane(j)
                    && inks[i].joins(&inks[j])
                    && (across.is_none() || !self.reveals_edge(i, j, add(a, mul(sub(b, a), mid)), sub(b, a)))
            }) {
                hidden.push([pair[0], pair[1]]);
            }
        }
        self.cuts.clear();
        self.spans.clear();
    }
}
