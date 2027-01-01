//! Net wall solids shared by IFC and material takeoff. Work on the same height bands
//! and trimmed layer outlines as section cuts. Never add a return on top of its host.
use super::*;
use crate::walls::{Plane, Prism, run_on};

pub struct Part {
    pub layer: Layer,
    pub solid: Prism,
}

pub struct Body {
    pub parts: Vec<Part>,
    /// Thickness measured vertically and horizontal area in mm², including the overhang.
    pub boards: Vec<(Layer, f64)>,
}

struct Cut {
    ring: Vec<P2>,
    bottom: Plane,
    top: Plane,
}

fn cutouts(m: &Model, id: Id, w: &Wall, boards: &mut Vec<(Layer, f64)>) -> Option<(Vec<Cut>, bool)> {
    let (ext, int) = walls::faces(m, w);
    let axis = w.axis();
    let ring = |span: [f64; 2], a: f64, b: f64| {
        let (lo, hi) = (a.min(b), a.max(b));
        vec![axis.at(span[0], lo), axis.at(span[1], lo), axis.at(span[1], hi), axis.at(span[0], hi)]
    };
    let mut cuts = Vec::new();
    let mut needs_recess = false;
    let host = m.guid(id);
    for e in m.lookup().referrers(&host).filter_map(|k| m.elements.get(k)) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        if o.host != host {
            continue;
        }
        let h = rectangle(m, w, e, o)?;
        let span = [h.s0, h.s1];
        // What is open of the wall, as drawings have it: the hole, or the shape its reveal and its lintel give it.
        match shaped(m, e) {
            Some(t) => {
                needs_recess = true;
                cuts.extend(t.open.into_iter().map(|(outline, z)| Cut {
                    ring: outline.into_iter().map(|q| axis.at(q.0, q.1)).collect(),
                    bottom: Plane::flat(z[0]),
                    top: Plane::flat(z[1]),
                }));
            }
            None => cuts.push(Cut { ring: ring(span, int - PAST, ext + PAST), bottom: Plane::flat(h.bottom), top: Plane::flat(h.top) }),
        }
        // A board of the window's own is the window's, and counts with it: here it only takes its place from the wall.
        for b in own_boards(m, w, e, h.bottom) {
            needs_recess = true;
            cuts.push(Cut { ring: ring(b.s, b.off[0], b.off[1]), bottom: Plane::flat(b.z[0]), top: Plane::flat(b.z[1]) });
        }
        let Some((_, _, all)) = placed(m, e) else { continue };
        for p in all {
            let width = p.edge - p.frame;
            let layer =
                Layer { material: p.sill.material.clone(), function: Function::Finish, thickness: p.sill.thickness, ..Default::default() };
            boards.push((layer, (p.s[1] - p.s[0]) * width.abs()));
            // Level under the frame, and sloping from there on.
            let from = p.frame + width.signum() * p.level.min(width.abs());
            if p.level > LEAST {
                let (bottom, top) = (Plane::flat(p.z - p.sill.thickness), Plane::flat(p.z));
                cuts.push(Cut { ring: ring(p.s, p.frame, from), bottom, top });
            }
            let g = axis.tangent(0.0).perp() * (-width.signum() * p.sill.slope / 100.0);
            let top = Plane { z: p.z - g.dot(axis.at(0.0, from)), g };
            let bottom = Plane { z: top.z - p.sill.thickness, g };
            cuts.push(Cut { ring: ring(p.s, from, p.edge), bottom, top });
            if p.sill.slope > 0.0 {
                let gap = if p.gap.is_empty() { ring(span, from, p.edge) } else { p.gap.iter().map(|q| axis.at(q.0, q.1)).collect() };
                cuts.push(Cut { ring: gap, bottom: top, top: Plane::flat(p.z) });
            }
        }
    }
    Some((cuts, needs_recess))
}

/// None keeps the ordinary authoring and export path, including non-rectangular voids.
pub fn body(m: &Model, id: Id) -> Option<Body> {
    let w = m.wall(id).filter(|w| w.attach_base.is_none() && w.attach_top.is_none() && !m.solid_target(id) && layered_host(m, w))?;
    if !walls::openings_of(m, id, None)
        .any(|e| name_of(m, e).is_some() || matches!(e, Element::Door(o) | Element::Window(o) if m.opening_board(o)))
    {
        return None;
    }
    let mut boards = Vec::new();
    let (cuts, needs_recess) = cutouts(m, id, w, &mut boards)?;
    let mut strata = run_on::strata(m, id, None, &|_| true).unwrap_or_default();
    if strata.is_empty() {
        // A reveal or an object's sill can cut a wall without turning any layers.
        if (!needs_recess && boards.is_empty()) || !around(m, id).is_empty() {
            return None;
        }
        strata.push(run_on::Stratum { z: (m.base_z(w), m.top_z(w)), skins: None, beyond: Vec::new() });
    }
    let layers = layers(m, id);
    let mut parts = Vec::new();
    for band in strata {
        let lo = band.z.0.max(m.base_z(w));
        let hi = band.z.1.min(m.top_z(w));
        if hi <= lo {
            continue;
        }
        let (rings, turned) = if let Some(s) = band.skins {
            (s.rings, s.turned)
        } else {
            let geometry = walls::layer_geometry_at(m, id, None, Some((lo + hi) / 2.0));
            let count = m.type_layers("wall", &w.type_name).len().min(geometry.lines.len().saturating_sub(1));
            ((0..count).map(|i| (i, geometry.band(i))).collect(), Vec::new())
        };
        for (i, (k, ring)) in rings.into_iter().enumerate() {
            let mut layer = layers.get(k)?.clone();
            if let Some((_, t)) = turned.iter().find(|(index, _)| *index == i) {
                layer.thickness = *t;
            } else if k >= m.type_layers("wall", &w.type_name).len() {
                // A lintel can have an explicit depth different from that of the core.
                let (min, max) =
                    ring.iter().map(|q| w.axis().project(*q).1).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| (a.min(d), b.max(d)));
                layer.thickness = max - min;
            }
            let mut pieces = vec![Prism { ring, bottom: Plane::flat(lo), top: Plane::flat(hi), curve: None, section_skin: None }];
            for cut in &cuts {
                if cut.ring.iter().all(|q| cut.bottom.at(*q) >= hi) || cut.ring.iter().all(|q| cut.top.at(*q) <= lo) {
                    continue;
                }
                pieces = walls::subtract_prism(pieces, &cut.ring, cut.bottom, cut.top);
            }
            for solid in pieces.into_iter().filter(|p| walls::prism_volume(p) > 1e-5) {
                parts.push(Part { layer: layer.clone(), solid });
            }
        }
    }
    (!parts.is_empty()).then_some(Body { parts, boards })
}

impl Body {
    pub fn volume(&self) -> f64 {
        self.parts.iter().map(|p| walls::prism_volume(&p.solid)).sum()
    }

    pub(crate) fn amounts(&self) -> impl Iterator<Item = (&Layer, f64, f64)> {
        self.parts
            .iter()
            .map(|p| {
                let volume = walls::prism_volume(&p.solid);
                (&p.layer, volume / p.layer.thickness.max(LEAST) / 1e6, volume / 1e9)
            })
            .chain(self.boards.iter().map(|(layer, a)| (layer, *a / 1e6, a * layer.thickness / 1e9)))
    }
}
