//! Cross-sections in a wall type's local transverse/vertical plane, in mm.
//! Each section is swept through the same prisms as a straight layered wall,
//! so wall ends, opening cuts, base offsets and height edits remain live.
use crate::geom::{self, P2};
use crate::model::{Model, Wall};
use crate::walls::{Plane, Prism, faces};
use serde::{Deserialize, Serialize};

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
    pub(crate) fn bounds(&self) -> (P2, P2) {
        let mut lo = P2(f64::INFINITY, f64::INFINITY);
        let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in self.skins.iter().flat_map(|s| &s.outline) {
            lo = P2(lo.0.min(p.0), lo.1.min(p.1));
            hi = P2(hi.0.max(p.0), hi.1.max(p.1));
        }
        (lo, hi)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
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
        if hi.0 - lo.0 < 0.01 || hi.1 - lo.1 < 0.01 {
            return Err("degenerate wall section".into());
        }
        Ok(())
    }

    /// Divide a non-convex section into strips where both outline edges are
    /// linear. Split at every X vertex, pairing crossings by the even-odd rule.
    pub(crate) fn sweep(&self, m: &Model, w: &Wall, body: Vec<Prism>) -> Vec<Prism> {
        let (lo, hi) = self.bounds();
        let base = m.base_z(w);
        let up = m.top_z(w) - base;
        let (outer, inner) = faces(m, w);
        let n = (w.end - w.start).unit().perp();
        let x = |p: P2| (p - w.start).dot(n);
        let mut out = Vec::new();
        for (skin_id, skin) in self.skins.iter().enumerate() {
            let r: Vec<_> = skin
                .outline
                .iter()
                .map(|p| P2(inner + (p.0 - lo.0) * (outer - inner) / (hi.0 - lo.0), base + (p.1 - lo.1) * up / (hi.1 - lo.1)))
                .collect();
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
                for pair in planes.chunks_exact(2) {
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
