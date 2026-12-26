//! A shell's solids: its panels less what its outline and its holes cut away, laid on as thick as its layers are.

use super::Cut;
use super::Edge;
use super::Shell;
use super::surface::Surface;
use crate::curtain::Region;
use crate::geom;
use crate::geom::P2;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;
use std::collections::BTreeMap;

pub(crate) type Mesh = Vec<[P3; 3]>;

/// What is left of a panel smaller than this is nothing, mm².
const SLIVER: f64 = 0.01;

/// How near a side of its panel a corner of what is left counts as on it, mm.
const ON: f64 = 1e-3;

/// A plane this near to edge on is taken as edge on: the sine of the angle between.
const EDGE_ON: f64 = 1e-4;

/// A shell in its own axes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    /// Its reference surface less its holes, seen from the side its body is on.
    pub reference: Mesh,
    /// Each layer closed.
    pub layers: Vec<Mesh>,
    /// The lines round its reference surface and its holes, and where its panels meet at a corner.
    pub edges: Vec<[P3; 2]>,
}

/// One panel in its own plane.
struct Flat {
    origin: P3,
    axes: [P3; 2],
    normal: P3,
    ring: Vec<P2>,
}

impl Flat {
    fn of(surface: &Surface, panel: &[u32]) -> Flat {
        let at = |k: usize| surface.at[panel[k] as usize];
        let normal = surface.normal(panel);
        let x = unit(sub(at(1), at(0)));
        let mut flat = Flat { origin: at(0), axes: [x, cross(normal, x)], normal, ring: Vec::new() };
        flat.ring = (0..panel.len()).map(|k| flat.local(at(k))).collect();
        flat
    }

    fn local(&self, p: P3) -> P2 {
        let d = sub(p, self.origin);
        P2(dot(d, self.axes[0]), dot(d, self.axes[1]))
    }

    fn out(&self, p: P2) -> P3 {
        add(self.origin, add(mul(self.axes[0], p.0), mul(self.axes[1], p.1)))
    }

    /// How much of each corner's way `p` goes.
    fn shares(&self, p: P2) -> Vec<f64> {
        if let [a, b, c] = self.ring[..] {
            let whole = (b - a).cross(c - a);
            let (v, w) = ((p - a).cross(c - a) / whole, (b - a).cross(p - a) / whole);
            return vec![1. - v - w, v, w];
        }
        // Its first two corners and its last two are parallel sides.
        let [a, b, c, d] = self.ring[..] else { return Vec::new() };
        let up = (b - a).unit().perp();
        let t = (p - a).dot(up) / (d - a).dot(up);
        let (from, to) = (a + (d - a) * t, b + (c - b) * t);
        let s = if from.dist(to) > 1e-9 { (p - from).dot(to - from) / (to - from).dot(to - from) } else { 0.5 };
        vec![(1. - s) * (1. - t), s * (1. - t), s * t, (1. - s) * t]
    }

    /// The panel's box, on its plane.
    fn reach(&self) -> [P2; 2] {
        bounds(&self.ring)
    }
}

fn bounds(ring: &[P2]) -> [P2; 2] {
    ring.iter().fold([P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)], |[lo, hi], p| {
        [P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))]
    })
}

/// An outline or a hole ready to be laid on one panel after another.
struct Stencil {
    frame: super::Frame,
    ring: Vec<P2>,
}

impl Stencil {
    fn of(cut: &Cut) -> Result<Stencil, String> {
        let mut ring: Vec<P2> = Vec::new();
        for axis in cut.path.curve(true).segments() {
            let piece = super::surface::tangents(&axis, axis.radius().map_or(1., crate::object::sketch::contour_pitch));
            ring.extend(piece.into_iter().skip(usize::from(!ring.is_empty())));
            if ring.len() > crate::model::MAX_POINTS {
                return Err("an outline of it takes too many points".into());
            }
        }
        ring.pop();
        if ring.len() < 3 || geom::area(&ring).abs() < SLIVER {
            return Err("an outline of it holds no area".into());
        }
        if geom::area(&ring) < 0. {
            ring.reverse();
        }
        Ok(Stencil { frame: cut.sheet.frame(), ring })
    }

    /// What of `flat`'s plane it covers, seen square to its own.
    fn on(&self, flat: &Flat) -> Vec<Region> {
        let [x, y, through] = self.frame.axes;
        let facing = dot(flat.normal, through);
        if facing.abs() > EDGE_ON {
            let lay = |p: &P2| {
                let q = self.frame.out([p.0, p.1, 0.]);
                flat.local(add(q, mul(through, dot(flat.normal, sub(flat.origin, q)) / facing)))
            };
            return vec![Region::of(&[self.ring.iter().map(lay).collect()])];
        }
        // Edge on it covers whole strips: where the panel's plane passes between its lines.
        let along = unit(cross(flat.normal, through));
        let from = self.frame.local(flat.origin);
        let (from, way) = (P2(from[0], from[1]), P2(dot(along, x), dot(along, y)));
        let mut hits: Vec<f64> = geom::ring_edges(&self.ring)
            .filter_map(|(a, b)| {
                let (sa, sb) = (way.cross(a - from), way.cross(b - from));
                ((sa > 0.) != (sb > 0.)).then(|| (a + (b - a) * (sa / (sa - sb)) - from).dot(way))
            })
            .collect();
        hits.sort_by(f64::total_cmp);
        let across = P2(dot(along, flat.axes[0]), dot(along, flat.axes[1]));
        let [lo, hi] = flat.reach();
        let long = 2. * lo.dist(hi) + 1.;
        let up = across.perp() * long;
        hits.as_chunks::<2>()
            .0
            .iter()
            .map(|[from, to]| {
                let (a, b) = (across * from.max(-long), across * to.min(long));
                Region::of(&[vec![a - up, b - up, b + up, a + up]])
            })
            .collect()
    }
}

/// A line on two panels, from its lower corner, and what of it each panel still reaches, in hundredths of its length.
type Seams = BTreeMap<(u32, u32), Vec<(usize, f64, f64)>>;

/// The corners of what is left, each on the reference surface with the way it goes from there.
#[derive(Default)]
struct Laid {
    at: Vec<P3>,
    out: Vec<P3>,
    tris: Vec<[u32; 3]>,
    /// The open lines round it, its inside to the left seen from the far side.
    rim: Vec<[u32; 2]>,
    /// The normal at each open line.
    ways: Vec<P3>,
}

impl Laid {
    fn corner(&mut self, at: P3, out: P3) -> u32 {
        self.at.push(at);
        self.out.push(out);
        self.at.len() as u32 - 1
    }

    fn place(&self, i: u32, depth: f64) -> P3 {
        add(self.at[i as usize], mul(self.out[i as usize], depth))
    }

    /// The solid between two depths.
    fn solid(&self, near: f64, far: f64) -> Mesh {
        let mut out = Mesh::with_capacity(2 * self.tris.len() + 2 * self.rim.len());
        let mut push = |t: [P3; 3]| {
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                out.push(t);
            }
        };
        for [a, b, c] in &self.tris {
            push([self.place(*a, far), self.place(*b, far), self.place(*c, far)]);
            push([self.place(*a, near), self.place(*c, near), self.place(*b, near)]);
        }
        for [a, b] in &self.rim {
            let [a0, b0, b1, a1] = [self.place(*a, near), self.place(*b, near), self.place(*b, far), self.place(*a, far)];
            push([a0, b0, b1]);
            push([a0, b1, a1]);
        }
        out
    }

    fn reference(&self) -> Mesh {
        self.tris.iter().map(|t| t.map(|i| self.at[i as usize])).collect()
    }

    /// Its open edges cut along `way` of their line and of their panel's normal, instead of square to the surface.
    fn lean(&mut self, way: impl Fn(P3, P3) -> P3) {
        // The corners of neighbouring panels stand in one place under numbers of their own.
        let key = |p: P3| p.map(|v| (v * 1e3).round() as i64);
        let mut around: BTreeMap<[i64; 3], (Vec<P3>, Vec<P3>)> = BTreeMap::new();
        for ([a, b], normal) in self.rim.iter().zip(&self.ways) {
            let (from, to) = (self.at[*a as usize], self.at[*b as usize]);
            let line = unit(sub(to, from));
            let cut = unit(cross(line, way(line, *normal)));
            for p in [from, to] {
                let (normals, cuts) = around.entry(key(p)).or_default();
                if !normals.iter().any(|n| dot(*n, *normal) > 1. - 1e-9) {
                    normals.push(*normal);
                }
                cuts.push(cut);
            }
        }
        for (at, out) in self.at.iter().zip(&mut self.out) {
            let Some((normals, cuts)) = around.get(&key(*at)) else { continue };
            // It stays on the far side of each panel, and there as near each cut as it can be.
            let leant = match normals[..] {
                [n] => {
                    let x = unit(if n[0].abs() < 0.9 { cross(n, [1., 0., 0.]) } else { cross(n, [0., 1., 0.]) });
                    let y = cross(n, x);
                    let (mut a, mut b, mut c, mut d, mut e) = (1e-9, 0., 1e-9, 0., 0.);
                    for w in cuts {
                        let (u, v, k) = (dot(*w, x), dot(*w, y), -dot(*w, n));
                        (a, b, c, d, e) = (a + u * u, b + u * v, c + v * v, d + u * k, e + v * k);
                    }
                    let whole = a * c - b * b;
                    add(n, add(mul(x, (d * c - b * e) / whole), mul(y, (a * e - b * d) / whole)))
                }
                [n, m] => {
                    let seam = unit(cross(n, m));
                    let middle = mul(add(n, m), 1. / (1. + dot(n, m)));
                    let (over, under) = cuts.iter().fold((0., 1e-9), |(over, under), w| {
                        let s = dot(*w, seam);
                        (over - dot(*w, middle) * s, under + s * s)
                    });
                    add(middle, mul(seam, over / under))
                }
                _ => *out,
            };
            if dot(leant, leant) < 100. {
                *out = leant;
            }
        }
    }
}

/// The panels, less what the outline and the holes leave out.
fn lay(surface: &Surface, outline: Option<&Stencil>, holes: &[Stencil]) -> Laid {
    let mut laid = Laid::default();
    let mut seams = Seams::new();
    let mut sides: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for panel in &surface.panels {
        for (k, a) in panel.iter().enumerate() {
            let b = panel[(k + 1) % panel.len()];
            *sides.entry(((*a).min(b), (*a).max(b))).or_default() += 1;
        }
    }
    let mut normals = Vec::with_capacity(surface.panels.len());
    for (which, panel) in surface.panels.iter().enumerate() {
        let flat = Flat::of(surface, panel);
        normals.push(flat.normal);
        let whole = Region { outline: flat.ring.clone(), holes: Vec::new() };
        let kept = outline.map(|o| o.on(&flat));
        let [lo, hi] = flat.reach();
        let near = |r: &Region| {
            let (a, b) = r.bounds();
            a.0 <= hi.0 + ON && b.0 >= lo.0 - ON && a.1 <= hi.1 + ON && b.1 >= lo.1 - ON
        };
        let cuts: Vec<Region> = holes.iter().flat_map(|h| h.on(&flat)).filter(near).collect();
        let left = if kept.is_none() && cuts.is_empty() { vec![whole] } else { whole.less(kept.as_deref(), &cuts, SLIVER) };
        for region in left {
            let mut at: Vec<P3> = Vec::new();
            let mut rings: Vec<Vec<u32>> = Vec::new();
            let first = laid.at.len() as u32;
            for ring in region.rings() {
                let from = at.len() as u32;
                for p in ring {
                    let out = flat.shares(*p).iter().zip(panel).fold([0.; 3], |v, (s, i)| add(v, mul(surface.out[*i as usize], *s)));
                    at.push(flat.out(*p));
                    laid.corner(flat.out(*p), out);
                }
                rings.push((from..at.len() as u32).collect());
                for (k, (a, b)) in geom::ring_edges(ring).enumerate() {
                    let ends = [first + from + k as u32, first + from + ((k + 1) % ring.len()) as u32];
                    // On a side of the panel it may meet what is left of the next.
                    let side = (0..panel.len()).find(|i| {
                        let (c, d) = (flat.ring[*i], flat.ring[(i + 1) % panel.len()]);
                        geom::dist_to_segment(a, c, d) < ON && geom::dist_to_segment(b, c, d) < ON
                    });
                    let shared = side.map(|i| (i, panel[i], panel[(i + 1) % panel.len()]));
                    match shared.filter(|(_, c, d)| sides.get(&((*c).min(*d), (*c).max(*d))) == Some(&2)) {
                        Some((i, c, d)) => {
                            let (from, to) = (flat.ring[i], flat.ring[(i + 1) % panel.len()]);
                            let (mut s, mut t) = (geom::param_on_segment(a, from, to), geom::param_on_segment(b, from, to));
                            if c > d {
                                (s, t) = (1. - s, 1. - t);
                            }
                            seams.entry((c.min(d), c.max(d))).or_default().push((which, s, t));
                        }
                        None => {
                            laid.rim.push(ends);
                            laid.ways.push(flat.normal);
                        }
                    }
                }
            }
            laid.tris.extend(crate::object::face_triangles(&rings, &at).into_iter().map(|t| t.map(|i| first + i)));
        }
    }
    // Between two panels only what one of them reaches and the other doesn't is an edge.
    for ((a, b), spans) in seams {
        let ends = [a, b].map(|i| (surface.at[i as usize], surface.out[i as usize]));
        let at = |t: f64| {
            let mix = |p: P3, q: P3| add(mul(p, 1. - t), mul(q, t));
            (mix(ends[0].0, ends[1].0), mix(ends[0].1, ends[1].1))
        };
        let long = dot(sub(ends[1].0, ends[0].0), sub(ends[1].0, ends[0].0)).sqrt().max(1e-9);
        let mut stops: Vec<f64> = spans.iter().flat_map(|(_, s, t)| [*s, *t]).collect();
        stops.sort_by(f64::total_cmp);
        stops.dedup_by(|p, q| (*p - *q).abs() * long < ON);
        for w in stops.windows(2) {
            let middle = (w[0] + w[1]) * 0.5;
            let over: Vec<_> = spans.iter().filter(|(_, s, t)| s.min(*t) < middle && middle < s.max(*t)).collect();
            let [(which, s, t)] = over[..] else { continue };
            let (from, to) = if s < t { (w[0], w[1]) } else { (w[1], w[0]) };
            let ends = [from, to].map(|t| {
                let (p, out) = at(t);
                laid.corner(p, out)
            });
            laid.rim.push(ends);
            laid.ways.push(normals[*which]);
        }
    }
    laid
}

/// Where neighbouring panels turn more than a smooth surface's do.
fn corners(surface: &Surface, laid: &Laid) -> Vec<[P3; 2]> {
    let mut edges: Vec<[P3; 2]> = laid.rim.iter().map(|e| e.map(|i| laid.at[i as usize])).collect();
    let mut met: BTreeMap<(u32, u32), P3> = BTreeMap::new();
    for panel in &surface.panels {
        let n = surface.normal(panel);
        for (k, a) in panel.iter().enumerate() {
            let b = panel[(k + 1) % panel.len()];
            if let Some(other) = met.insert(((*a).min(b), (*a).max(b)), n)
                && dot(n, other) < crate::view3d::SMOOTH.to_radians().cos()
            {
                edges.push([surface.at[*a as usize], surface.at[b as usize]]);
            }
        }
    }
    edges
}

pub(super) fn build(s: &Shell, thickness: f64, depths: &[f64]) -> Result<Body, String> {
    if !(thickness > 0. && thickness.is_finite()) {
        return Err(format!("its type is {thickness} mm thick"));
    }
    let surface = Surface::of(s, thickness)?;
    let outline = s.outline.as_ref().map(Stencil::of).transpose()?;
    let holes = s.holes.iter().map(Stencil::of).collect::<Result<Vec<_>, _>>()?;
    let mut laid = lay(&surface, outline.as_ref(), &holes);
    if laid.tris.is_empty() {
        return Err("its outline and its holes leave nothing of it".into());
    }
    let mut body = Body { reference: laid.reference(), edges: corners(&surface, &laid), layers: Vec::new() };
    // An edge no nearer the surface than its shallowest, else square to it.
    let steep = |way: P3, n: P3| if dot(way, n) < super::MIN_EDGE.to_radians().sin() { n } else { way };
    match s.edge {
        Edge::Perpendicular => {}
        Edge::Vertical => {
            let up = s.frame(0.).unturn([0., 0., 1.]);
            laid.lean(|line, n| {
                let way = unit(sub(up, mul(line, dot(up, line))));
                steep(if dot(way, n) < 0. { mul(way, -1.) } else { way }, n)
            });
        }
        Edge::Custom => {
            let (sin, cos) = s.edge_angle.to_radians().sin_cos();
            laid.lean(|line, n| add(mul(n, sin), mul(cross(line, n), cos)));
        }
    }
    body.layers = depths.windows(2).map(|w| laid.solid(w[0], w[1])).collect();
    Ok(body)
}
