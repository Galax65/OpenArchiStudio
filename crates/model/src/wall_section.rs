//! Cross-sections in a wall type's local transverse/vertical plane, in mm.
//! Each section is swept through the same prisms as a straight layered wall,
//! so wall ends, opening cuts, base offsets and height edits remain live.

use crate::geom;
use crate::geom::P2;
use crate::model::Model;
use crate::model::Wall;
use crate::walls::Plane;
use crate::walls::Prism;
use crate::walls::faces;
use serde::Deserialize;
use serde::Serialize;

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
        }
        let (lo, hi) = self.bounds();
        if hi.0 - lo.0 < MIN_SPAN || hi.1 - lo.1 < MIN_SPAN {
            return Err("degenerate wall section".into());
        }
        Ok(())
    }

    /// Cut the transverse profile at plan height. Merge adjacent strips
    /// before clipping the plan, so separate skins share one outer contour.
    pub(crate) fn at_height(&self, m: &Model, w: &Wall, z: f64, parts: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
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
        for skin in &self.skins {
            let mut xs = Vec::new();
            for (&p, &q) in skin.outline.iter().zip(skin.outline.iter().cycle().skip(1)) {
                if (p.1 <= y) != (q.1 <= y) {
                    xs.push(offset(p.0 + (q.0 - p.0) * (y - p.1) / (q.1 - p.1)));
                }
            }
            xs.sort_by(f64::total_cmp);
            spans.extend(xs.as_chunks().0.iter().map(|&[a, b]| (a, b)));
        }
        Self::clip_spans(w, spans, parts)
    }

    pub fn projected(&self, m: &Model, w: &Wall, parts: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
        let (lo, hi) = self.bounds();
        let (outer, inner) = faces(m, w);
        let x = |p: &P2| inner + (p.0 - lo.0) * (outer - inner) / (hi.0 - lo.0);
        let spans = self
            .skins
            .iter()
            .map(|skin| {
                let start = skin.outline.iter().map(x).fold(f64::INFINITY, f64::min);
                let end = skin.outline.iter().map(x).fold(f64::NEG_INFINITY, f64::max);
                (start, end)
            })
            .collect();
        Self::clip_spans(w, spans, parts)
    }

    fn clip_spans(w: &Wall, mut spans: Vec<(f64, f64)>, parts: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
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
                let r = geom::clip(&r, |p| b - x(p));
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
        for r in &mut rings {
            if geom::area(r) < 0. {
                r.reverse()
            }
        }
        let mut edges = Vec::new();
        for (i, ring) in rings.iter().enumerate() {
            for (p, q) in geom::ring_edges(ring) {
                let v = q - p;
                if v.1 <= 1e-6 {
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
    pub(crate) fn sweep(&self, m: &Model, w: &Wall, body: Vec<Prism>) -> Vec<Prism> {
        let n = (w.end - w.start).unit().perp();
        let x = |p: P2| (p - w.start).dot(n);
        let mut out = Vec::new();
        for (skin_id, r) in self.contours(m, w).enumerate() {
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
                        let ring = geom::clip(&ring, |p| b - x(p));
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
