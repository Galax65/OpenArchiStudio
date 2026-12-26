//! Shells in flat views: their outline from above, and the layers a plan or a section cuts.

use super::Drawing;
use super::INK;
use super::POCHE;
use super::Part;
use super::cut_layer;
use super::ink_cut;
use super::override_patterns;
use crate::geom;
use crate::geom::P2;
use crate::graphics::Detail;
use crate::graphics::Look;
use crate::model::Model;
use crate::pen::Pen;
use crate::shells::Shell;
use crate::styles::BY_CATEGORY;

/// Shell `s` in a plan cut at `z`: its outline, then what the plane cuts of it unless it shows by its outlines only.
pub(super) fn plan(d: &mut Drawing, m: &Model, s: &Shell, z: f64, look: &Look) {
    let id = d.owner.unwrap_or_default();
    let outlines = s.outlines(m);
    if !look.no_fill(id, false) {
        override_patterns(d, m, &outlines, false, (P2(0., 0.), 0.));
    }
    for ring in &outlines {
        d.line(ring, BY_CATEGORY, INK, true);
    }
    if m.plan_symbol(id).is_some_and(|symbol| symbol.display == crate::project_layers::Representation::Outlines) {
        return;
    }
    let cut = s.cut_at(m, z);
    if cut.is_empty() {
        return;
    }
    let rings: Vec<Vec<P2>> = cut.iter().flat_map(|(_, rings)| rings.iter().cloned()).collect();
    let before = d.part;
    d.part(Part::Cut);
    if !look.no_fill(id, true) {
        d.fill(&rings, look.cut_fill(id, POCHE));
        override_patterns(d, m, &rings, true, (P2(0., 0.), 0.));
    }
    if d.detail != Detail::Coarse {
        let skins: Vec<(usize, Vec<P2>)> = cut
            .into_iter()
            .filter_map(|(k, rings)| Some((k?, rings)))
            .flat_map(|(k, rings)| rings.into_iter().map(move |r| (k, r)))
            .collect();
        layers(d, m, s, &skins);
    }
    let owned: Vec<_> = rings.into_iter().map(|r| (id, r)).collect();
    for (_, runs) in super::cut_edges(&owned, 1. / d.view.scale, &|_| true) {
        for run in runs {
            ink_cut(d, &run);
        }
    }
    d.part(before);
}

/// What is cut of each layer, in its material's pattern, running along the layer; a thin line between two of them.
pub(super) fn layers(d: &mut Drawing, m: &Model, s: &Shell, cut: &[(usize, Vec<P2>)]) {
    let types = m.type_layers("shell", &s.type_name);
    for (k, ring) in cut {
        let Some(layer) = types.get(*k) else { continue };
        // Along its longest side.
        let long = geom::ring_edges(ring).max_by(|(a, b), (c, d)| a.dist(*b).total_cmp(&c.dist(*d)));
        let along = long.map(|(a, b)| (b - a).unit()).filter(|u| u.length() > 0.5).unwrap_or(P2(1., 0.));
        // One way whichever way its ring runs.
        let along = if along.0 < -1e-9 || along.0.abs() <= 1e-9 && along.1 < 0. { along * -1. } else { along };
        cut_layer(d, m, layer, ring, along, layer.thickness * d.view.scale);
    }
    // Where a layer meets the next: the sides of its rings that lie on one of the other's.
    let before = d.part;
    d.part(Part::Pattern);
    for (k, ring) in cut {
        for (_, other) in cut.iter().filter(|(j, _)| j > k) {
            for (a, b) in geom::ring_edges(ring) {
                for (p, q) in shared(a, b, other) {
                    d.line(&[p, q], Pen::PROJECTION, INK, false);
                }
            }
        }
    }
    d.part(before);
}

/// The parts of the line from `a` to `b` that lie on a side of `ring`.
fn shared(a: P2, b: P2, ring: &[P2]) -> Vec<(P2, P2)> {
    const NEAR: f64 = 0.01;
    let long = a.dist(b);
    if long < NEAR {
        return Vec::new();
    }
    let u = (b - a) * (1. / long);
    geom::ring_edges(ring)
        .filter(|(p, q)| u.cross(*p - a).abs() < NEAR && u.cross(*q - a).abs() < NEAR)
        .filter_map(|(p, q)| {
            let (s, t) = (u.dot(p - a), u.dot(q - a));
            let (from, to) = (s.min(t).max(0.), s.max(t).min(long));
            (to - from > NEAR).then(|| (a + u * from, a + u * to))
        })
        .collect()
}
