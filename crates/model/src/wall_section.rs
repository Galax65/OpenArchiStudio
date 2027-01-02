//! Cross-sections in a wall type's local transverse/vertical plane, in mm.
//! Each section is swept through the same prisms as a straight layered wall,
//! so wall ends, opening cuts, base offsets and height edits remain live.

use crate::geom;
use crate::geom::P2;
use crate::model::Id;
use crate::model::Model;
use crate::model::Wall;
use crate::walls::Index;
use crate::walls::Plane;
use crate::walls::Prism;
use crate::walls::SectionEnd;
use crate::walls::faces;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeSet;

/// Minimum resolvable transverse or vertical span of a section, in mm.
pub(crate) const MIN_SPAN: f64 = 0.01;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub skins: Vec<Skin>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    pub outline: Vec<P2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// One-based sides of this contour to measure as exterior. No selection
    /// uses the rising outside edges. An explicit empty set measures none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exterior_edges: Option<BTreeSet<usize>>,
}

impl Skin {
    /// In the original vertex order, including clockwise contours.
    pub fn automatic_exterior(&self) -> BTreeSet<usize> {
        let sign = geom::area(&self.outline).signum();
        geom::ring_edges(&self.outline).enumerate().filter_map(|(i, (p, q))| ((q.1 - p.1) * sign > 1e-6).then_some(i + 1)).collect()
    }
}

impl Section {
    pub fn bounds(&self) -> (P2, P2) {
        let mut lo = P2(f64::INFINITY, f64::INFINITY);
        let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in self.skins.iter().flat_map(|s| &s.outline) {
            lo = P2(lo.0.min(p.0), lo.1.min(p.1));
            hi = P2(hi.0.max(p.0), hi.1.max(p.1));
        }
        (lo, hi)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.skins.is_empty()
            || self.skins.len() > 128
            || self.skins.iter().map(|s| s.outline.len()).sum::<usize>() > 2048
        {
            return Err("invalid wall section name or complexity".into());
        }
        for skin in &self.skins {
            let r = &skin.outline;
            if r.len() < 3 || r.iter().any(|p| !(p.0.abs() <= 1e6 && p.1.abs() <= 1e6)) || geom::area(r).abs() < 0.01 {
                return Err("invalid wall section outline".into());
            }
            if skin.exterior_edges.as_ref().is_some_and(|edges| edges.iter().any(|e| !(1..=r.len()).contains(e))) {
                return Err("invalid wall section exterior edge".into());
            }
        }
        let (lo, hi) = self.bounds();
        if hi.0 - lo.0 < MIN_SPAN || hi.1 - lo.1 < MIN_SPAN {
            return Err("degenerate wall section".into());
        }
        Ok(())
    }

    /// Cut the transverse profile at plan height. Merge adjacent strips
    /// before clipping the plan, so separate skins share one outer contour.
    pub(crate) fn at_height(&self, m: &Model, w: &Wall, z: f64, parts: Vec<Vec<P2>>, ends: [SectionEnd; 2]) -> Vec<Vec<P2>> {
        let (lo, hi) = self.bounds();
        let base = m.base_z(w);
        let rise = m.top_z(w) - base;
        if rise <= 0. || z < base || z > base + rise {
            return Vec::new();
        }
        let y = lo.1 + ((z - base) / rise).min(1. - 1e-10) * (hi.1 - lo.1);
        let (outer, inner) = faces(m, w);
        let offset = |x: f64| inner + (x - lo.0) * (outer - inner) / (hi.0 - lo.0);
        let mut spans = Vec::new();
        let mut caps = Vec::new();
        for skin in &self.skins {
            let mut xs = Vec::new();
            for (&p, &q) in skin.outline.iter().zip(skin.outline.iter().cycle().skip(1)) {
                if (p.1 <= y) != (q.1 <= y) {
                    xs.push(offset(p.0 + (q.0 - p.0) * (y - p.1) / (q.1 - p.1)));
                }
            }
            xs.sort_by(f64::total_cmp);
            if ends != [SectionEnd::Free; 2]
                && let [a, b] = xs.as_slice()
                && let Some(cap) = Cap::of(skin, *a, *b)
            {
                caps.push(cap);
            }
            spans.extend(xs.as_chunks().0.iter().map(|&[a, b]| (a, b)));
        }
        Self::clip_spans(w, spans, parts, ends, &caps)
    }

    pub fn projected(&self, m: &Model, id: Id, index: Option<&Index>, parts: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
        let Some(w) = m.wall(id) else { return Vec::new() };
        let ends = crate::walls::section_returns(m, id, index);
        let mut caps = Vec::new();
        let (lo, hi) = self.bounds();
        let (outer, inner) = faces(m, w);
        let x = |p: &P2| inner + (p.0 - lo.0) * (outer - inner) / (hi.0 - lo.0);
        let spans = self
            .skins
            .iter()
            .map(|skin| {
                let start = skin.outline.iter().map(x).fold(f64::INFINITY, f64::min);
                let end = skin.outline.iter().map(x).fold(f64::NEG_INFINITY, f64::max);
                if ends != [SectionEnd::Free; 2]
                    && let Some(cap) = Cap::of(skin, start, end)
                {
                    caps.push(cap);
                }
                (start, end)
            })
            .collect();
        Self::clip_spans(w, spans, parts, ends, &caps)
    }

    fn clip_spans(w: &Wall, mut spans: Vec<(f64, f64)>, parts: Vec<Vec<P2>>, ends: [SectionEnd; 2], caps: &[Cap]) -> Vec<Vec<P2>> {
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (start, end) in spans {
            if let Some(last) = merged.last_mut()
                && last.1 >= start - 1e-6
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        let normal = (w.end - w.start).unit().perp();
        let x = |p: P2| (p - w.start).dot(normal);
        let mut out = Vec::new();
        for (a, b) in merged {
            for part in &parts {
                let r = geom::clip(part, |p| x(p) - a);
                let mut r = geom::clip(&r, |p| b - x(p));
                extend_caps(w, ends, caps, &mut r);
                if r.len() >= 3 && geom::area(&r).abs() > 1e-6 {
                    out.push(r);
                }
            }
        }
        out
    }

    /// Skin contours in the section plane, in transverse offsets and world elevations.
    fn contours(&self, m: &Model, w: &Wall) -> impl Iterator<Item = Vec<P2>> {
        let (lo, hi) = self.bounds();
        let base = m.base_z(w);
        let up = m.top_z(w) - base;
        let (outer, inner) = faces(m, w);
        self.skins.iter().map(move |skin| {
            skin.outline
                .iter()
                .map(|p| P2(inner + (p.0 - lo.0) * (outer - inner) / (hi.0 - lo.0), base + (p.1 - lo.1) * up / (hi.1 - lo.1)))
                .collect()
        })
    }

    /// Exterior strips start at rising edges in a counterclockwise
    /// section. Where skins overlap, only the part outside every other
    /// skin can reach the finish. Coplanar interfaces cancel when the
    /// actual triangles are measured after openings and joins.
    pub(crate) fn exterior(&self, m: &Model, w: &Wall) -> Vec<(P2, P2, Option<P2>)> {
        let mut rings: Vec<_> = self.contours(m, w).collect();
        let mut reversed = Vec::with_capacity(rings.len());
        for r in &mut rings {
            let flip = geom::area(r) < 0.;
            if flip {
                // Keep the first corner in place. Edge 1 becomes edge n.
                r[1..].reverse();
            }
            reversed.push(flip);
        }
        let mut edges = Vec::new();
        for (i, ring) in rings.iter().enumerate() {
            for (j, (p, q)) in geom::ring_edges(ring).enumerate() {
                let v = q - p;
                let edge = if reversed[i] { ring.len() - j } else { j + 1 };
                if self.skins[i].exterior_edges.as_ref().map_or(v.1 <= 1e-6, |chosen| !chosen.contains(&edge)) {
                    continue;
                }
                let others = || rings.iter().enumerate().filter_map(|(j, r)| (i != j).then_some(r));
                let mut ts = vec![0., 1.];
                let mut folds = Vec::new();
                let u = v.unit();
                for r in others() {
                    for (a, b) in geom::ring_edges(r) {
                        ts.extend(geom::crossing(p, q, a, b));
                        // Only an opposing skin that shares a corner and spans the
                        // same edge can be the back of a fold. A parallel air gap
                        // and the ends of other strips are not contacts.
                        if w.takeoff_order.is_some()
                            && a.1 > b.1
                            && (p.dist(b) <= 0.001 || q.dist(a) <= 0.001)
                            && u.dot(b - p).abs() <= 0.001
                            && u.dot(a - q).abs() <= 0.001
                        {
                            let gap = P2((b - p).cross(u), (a - q).cross(u));
                            if gap.0.min(gap.1) >= -0.001 && gap.0.max(gap.1) > 0.001 {
                                folds.push(gap);
                            }
                        }
                    }
                }
                ts.sort_by(f64::total_cmp);
                for pair in ts.windows(2) {
                    let (a, b) = (p + v * pair[0], p + v * pair[1]);
                    if a.dist(b) > 1e-6 && !others().any(|r| geom::contains(r, (a + b) * 0.5)) {
                        let fold = match folds.as_slice() {
                            [gap] if a.dist(p) <= 0.001 && b.dist(q) <= 0.001 => Some(*gap),
                            _ => None,
                        };
                        edges.push((a, b, fold));
                    }
                }
            }
        }
        edges
    }

    /// Divide a non-convex section into strips where both outline edges are
    /// linear. Split at every X vertex, pairing crossings by the even-odd rule.
    pub(crate) fn sweep(&self, m: &Model, w: &Wall, body: Vec<Prism>, ends: [SectionEnd; 2]) -> Vec<Prism> {
        let n = (w.end - w.start).unit().perp();
        let x = |p: P2| (p - w.start).dot(n);
        let mut out = Vec::new();
        for (skin_id, r) in self.contours(m, w).enumerate() {
            let cap = if ends == [SectionEnd::Free; 2] {
                None
            } else {
                let [lo, _, hi, _] = geom::ring_box(&r, 0.);
                Cap::of(&self.skins[skin_id], lo, hi)
            };
            let mut xs: Vec<_> = r.iter().map(|p| p.0).collect();
            xs.sort_by(f64::total_cmp);
            xs.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
            for span in xs.windows(2) {
                let (a, b) = (span[0], span[1]);
                let mid = 0.5 * (a + b);
                let mut planes = Vec::new();
                for (&p, &q) in r.iter().zip(r.iter().cycle().skip(1)) {
                    if (p.0 <= mid) == (q.0 <= mid) {
                        continue;
                    }
                    let slope = (q.1 - p.1) / (q.0 - p.0);
                    let g = n * slope;
                    planes.push((p.1 + (mid - p.0) * slope, Plane { z: p.1 - p.0 * slope - w.start.dot(g), g }));
                }
                planes.sort_by(|a, b| a.0.total_cmp(&b.0));
                for pair in planes.as_chunks::<2>().0 {
                    for prism in &body {
                        let ring = geom::clip(&prism.ring, |p| x(p) - a);
                        let mut ring = geom::clip(&ring, |p| b - x(p));
                        extend_caps(w, ends, cap.as_slice(), &mut ring);
                        if ring.len() < 3 {
                            continue;
                        }
                        for (r, bottom) in envelope(ring, pair[0].1, prism.bottom, true) {
                            for (r, top) in envelope(r, pair[1].1, prism.top, false) {
                                let height = |p| top.at(p) - bottom.at(p);
                                if r.iter().any(|&p| height(p) > 1e-7) {
                                    let ring = geom::clip(&r, height);
                                    if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
                                        out.push(Prism { ring, bottom, top, curve: None, section_skin: Some(skin_id) });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

struct Cap {
    lo: f64,
    hi: f64,
    mitre: bool,
}

impl Cap {
    /// Determine the joint before scaling the type to this wall. Boards
    /// can have redundant collinear points. A round rail must have equal
    /// chords on one circle, with no side designated as exterior finish.
    fn of(skin: &Skin, lo: f64, hi: f64) -> Option<Self> {
        let r = &skin.outline;
        let [l, b, h, t] = geom::ring_box(r, 0.);
        if ((h - l) * (t - b) - geom::area(r).abs()).abs() < 1e-6 {
            return Some(Self { lo, hi, mitre: false });
        }
        if r.len() < 12 || !skin.exterior_edges.as_ref().is_some_and(BTreeSet::is_empty) {
            return None;
        }
        let centre = P2((l + h) * 0.5, (b + t) * 0.5);
        let radius = r[0].dist(centre);
        let chord = r[0].dist(r[1]);
        geom::ring_edges(r).all(|(p, q)| (p.dist(centre) - radius).abs() < 1e-6 && (p.dist(q) - chord).abs() < 1e-6).then_some(Self {
            lo,
            hi,
            mitre: true,
        })
    }
}

/// Work across the cap, preserving the existing sweep outside recognised
/// returns. A top view can see a narrow projecting skin over a wider one,
/// so keep the outermost station on each interval of their combined span.
fn extend_caps(w: &Wall, ends: [SectionEnd; 2], caps: &[Cap], ring: &mut Vec<P2>) {
    if caps.is_empty() {
        return;
    }
    let u = (w.end - w.start).unit();
    let length = w.end.dist(w.start);
    let s = |p: P2| (p - w.start).dot(u);
    let x = |p: P2| (p - w.start).dot(u.perp());
    let mut outline = Vec::new();
    let mut seen = [false; 2];
    for (p, q) in geom::ring_edges(ring) {
        let (a, b) = (x(p), x(q));
        if (a - b).abs() < 1e-7 {
            continue;
        }
        let end = s(p) > length / 2.;
        let k = usize::from(end);
        if seen[k] || (s(q) > length / 2.) != end {
            return;
        }
        seen[k] = true;
        if ends[k] == SectionEnd::Free {
            outline.extend([p, q]);
            continue;
        }
        if !caps.iter().any(|c| c.lo < a.max(b) - 1e-7 && c.hi > a.min(b) + 1e-7) {
            return;
        }
        let mut stops = vec![a, b];
        for cap in caps {
            stops.extend([cap.lo, cap.hi].into_iter().filter(|v| *v > a.min(b) + 1e-7 && *v < a.max(b) - 1e-7));
        }
        stops.sort_by(f64::total_cmp);
        stops.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
        if a > b {
            stops.reverse()
        }
        for pair in stops.windows(2) {
            let middle = (pair[0] + pair[1]) * 0.5;
            for &v in pair {
                // Both rails meet on the angle bisector. A board on the
                // stopped side keeps its existing cut against the host.
                let station = caps
                    .iter()
                    .filter(|c| c.lo <= middle && middle <= c.hi && (c.mitre || ends[k] == SectionEnd::Lap))
                    .map(|c| {
                        if c.mitre {
                            v
                        } else if end {
                            c.hi
                        } else {
                            c.lo
                        }
                    })
                    .reduce(f64::min);
                let point = match station {
                    Some(t) => (if end { w.end - u * t } else { w.start + u * t }) + u.perp() * v,
                    None => p + (q - p) * ((v - a) / (b - a)),
                };
                if outline.last().is_none_or(|p| point.dist(*p) > 1e-7) {
                    outline.push(point);
                }
            }
        }
    }
    if seen == [true; 2] && outline.len() >= 4 {
        *ring = outline;
    }
}

fn envelope(r: Vec<P2>, a: Plane, b: Plane, higher: bool) -> Vec<(Vec<P2>, Plane)> {
    let d = |p| if higher { a.at(p) - b.at(p) } else { b.at(p) - a.at(p) };
    if r.iter().all(|&p| d(p) >= -1e-7) {
        return vec![(r, a)];
    }
    if r.iter().all(|&p| d(p) <= 1e-7) {
        return vec![(r, b)];
    }
    vec![(geom::clip(&r, d), a), (geom::clip(&r, |p| -d(p)), b)]
}
