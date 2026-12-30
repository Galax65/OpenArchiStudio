//! Morphs in flat views: what of their edges a plan sees, what it cuts of them, and the building material of a cut.

use super::Drawing;
use super::INK;
use super::PAPER;
use super::POCHE;
use super::Part;
use super::PlanRange;
use super::cut_layer;
use super::ink_cut;
use super::override_patterns;
use crate::geom;
use crate::geom::P2;
use crate::graphics::Look;
use crate::model::Layer;
use crate::model::Model;
use crate::morphs::Morph;
use crate::project_layers::Representation;
use crate::project_layers::Stories;
use crate::styles::BY_CATEGORY;

/// Morph `s` in a plan of `range`, shown as its plan symbol's display says; whether it lies under the range, in its underlay.
/// None where the plan shows nothing of it.
pub(super) fn plan(d: &mut Drawing, m: &Model, s: &Morph, range: &PlanRange, look: &Look) -> Option<bool> {
    let id = d.owner.unwrap_or_default();
    let (bottom, top) = s.span(m)?;
    let symbol = m.plan_symbol(id);
    let absolute = range.absolute_limit.filter(|_| symbol.is_some_and(|s| s.absolute_limit));
    let range = range.for_projection(m, id);
    let explicit = absolute.is_none() && symbol.is_some_and(|symbol| symbol.stories != Stories::Relevant);
    let display = symbol.map_or(Representation::default(), |symbol| symbol.display);
    let over = matches!(display, Representation::ProjectedOverhead | Representation::Overhead);
    let reached = bottom < range.cut && top > range.depth && range.depth <= range.cut
        || over && bottom >= range.cut && bottom <= range.top && top >= range.depth;
    if !explicit && !reached {
        return None;
    }
    let begin = d.prims.len();
    let depth = if explicit { f64::NEG_INFINITY } else { range.depth };
    let covers = matches!(display, Representation::Projected | Representation::ProjectedOverhead | Representation::Symbolic);
    if covers && bottom < range.cut {
        let outlines = s.outlines(m);
        if !look.no_fill(id, false) {
            if let Some(pen) = symbol.and_then(|symbol| symbol.fill_pen) {
                let saved = d.part;
                d.part = Part::IndexedPen(pen);
                d.fill(&outlines, PAPER);
                d.part = saved;
            }
            override_patterns(d, m, &outlines, false, (P2(0., 0.), 0.));
        }
        for (a, b) in s.seen(m, depth, range.cut) {
            d.line(&[a, b], BY_CATEGORY, INK, false);
        }
    }
    match display {
        Representation::Outlines => s.outlines(m).iter().for_each(|ring| d.line(ring, BY_CATEGORY, INK, true)),
        Representation::Overhead => {
            s.seen(m, absolute.unwrap_or(f64::NEG_INFINITY), f64::INFINITY)
                .into_iter()
                .for_each(|(a, b)| d.dashed(&[a, b], BY_CATEGORY, INK, false));
        }
        Representation::ProjectedOverhead if top > range.cut => {
            s.seen(m, range.cut, f64::INFINITY).into_iter().for_each(|(a, b)| d.dashed(&[a, b], BY_CATEGORY, INK, false));
        }
        _ => (),
    }
    if !matches!(display, Representation::Outlines | Representation::Overhead) {
        cut(d, m, s, range.cut, look);
    }
    if let Some(symbol) = symbol {
        super::symbol_lines(d, m, begin, symbol);
    }
    Some(!explicit && range.under(top))
}

/// What the plane at `z` cuts of it, in its building material.
fn cut(d: &mut Drawing, m: &Model, s: &Morph, z: f64, look: &Look) {
    let id = d.owner.unwrap_or_default();
    let cut = s.cut_at(m, z);
    let before = d.part;
    d.part(Part::Cut);
    if !cut.rings.is_empty() {
        if !look.no_fill(id, true) {
            d.fill(&cut.rings, look.cut_fill(id, POCHE));
            override_patterns(d, m, &cut.rings, true, (P2(0., 0.), 0.));
        }
        if d.detail != crate::graphics::Detail::Coarse {
            material(d, m, s, &cut.rings);
        }
        let owned: Vec<_> = cut.rings.into_iter().map(|r| (id, r)).collect();
        for (_, runs) in super::cut_edges(&owned, 1. / d.view.scale, &|_| true) {
            runs.iter().for_each(|run| ink_cut(d, run));
        }
    }
    cut.lines.iter().for_each(|(a, b)| d.line(&[*a, *b], BY_CATEGORY, INK, false));
    d.part(before);
}

/// The layer a cut through it is of: all of it one building material.
pub(crate) fn layer(s: &Morph) -> Layer {
    Layer { material: s.material.clone(), ..Layer::default() }
}

/// What is cut of it in its building material's pattern.
pub(super) fn material(d: &mut Drawing, m: &Model, s: &Morph, rings: &[Vec<P2>]) {
    let layer = layer(s);
    for ring in rings {
        let (lo, hi) = ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), p| {
            (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))
        });
        let long = geom::ring_edges(ring).max_by(|(a, b), (c, e)| a.dist(*b).total_cmp(&c.dist(*e)));
        let along = long.map(|(a, b)| (b - a).unit()).filter(|u| u.length() > 0.5).unwrap_or(P2(1., 0.));
        let along = if along.0 < -1e-9 || along.0.abs() <= 1e-9 && along.1 < 0. { along * -1. } else { along };
        cut_layer(d, m, &layer, ring, along, (hi.0 - lo.0).min(hi.1 - lo.1) * d.view.scale);
    }
}
