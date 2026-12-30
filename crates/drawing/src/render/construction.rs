//! Construction display changes plan ink, never the source geometry, grips or snapping references.

use super::{BY_CATEGORY, BoxGrid, Drawing, Element, FAINT, Floor, INK, Id, Model, P2, geom, walls};
use crate::model_options::{BeamLines, Construction, SlabEdges};
use std::collections::BTreeMap;

// A numerical tolerance in mm for coincident faces. A small real reveal
// between separate slabs must remain visible.
const EPS: f64 = 1e-5;

struct Edge<'a> {
    id: Id,
    a: P2,
    b: P2,
    top: walls::Plane,
    material: Option<&'a str>,
    floor_type: &'a str,
    ccw: bool,
    index: usize,
}

impl Edge<'_> {
    /// Positive length contact, equal elevation at both ends, with
    /// the material lying on opposite sides of the common line.
    fn adjacent(&self, other: &Self) -> Option<(f64, f64)> {
        if self.id == other.id || self.material != other.material || self.material.is_none() && self.floor_type != other.floor_type {
            return None;
        }
        let length = self.a.dist(self.b);
        let direction = (self.b - self.a).unit();
        if length <= EPS
            || other.a.dist(other.b) <= EPS
            || (self.ccw == other.ccw) == ((other.b - other.a).dot(direction) > 0.)
            || [other.a, other.b].iter().any(|q| (*q - self.a).cross(direction).abs() > EPS)
        {
            return None;
        }
        let at = |q: P2| (q - self.a).dot(direction);
        let (x, y) = (at(other.a), at(other.b));
        let (lo, hi) = (x.min(y).max(0.), x.max(y).min(length));
        if hi - lo <= EPS
            || [lo, hi].into_iter().any(|s| {
                let p = self.a + direction * s;
                (self.top.at(p) - other.top.at(p)).abs() > EPS
            })
        {
            return None;
        }
        Some((lo / length, hi / length))
    }
}

type Spans = Vec<(f64, f64)>;

#[derive(Default)]
pub(super) struct Seams {
    intervals: BTreeMap<(Id, usize), Spans>,
}

impl Seams {
    pub(super) fn find(m: &Model, floors: &[(Id, &Floor, Option<Id>)], mode: SlabEdges) -> Self {
        if mode == SlabEdges::Show {
            return Self::default();
        }
        let mut edges = Vec::new();
        let mut boxes = Vec::new();
        for &(id, f, _) in floors {
            // A shaped slab has several different top planes. Keep its
            // boundary unless the height of the whole edge can be proved.
            if !f.shape.is_empty() {
                continue;
            }
            let top = m.floor_top(f);
            let material = m.type_layers("floor", &f.type_name).first().map(|l| l.material.as_str());
            let ccw = geom::area(&f.boundary) > 0.;
            for (index, (a, b)) in geom::ring_edges(&f.boundary).enumerate() {
                boxes.push((P2(a.0.min(b.0), a.1.min(b.1)), P2(a.0.max(b.0), a.1.max(b.1))));
                edges.push(Edge { id, a, b, top, material, floor_type: &f.type_name, ccw, index });
            }
        }
        let grid = BoxGrid::new(&boxes, EPS);
        let mut seams = Self::default();
        for (i, e) in edges.iter().enumerate() {
            for j in grid.near(i) {
                if let Some(span) = e.adjacent(&edges[j]) {
                    seams.intervals.entry((e.id, e.index)).or_default().push(span);
                }
            }
        }
        for spans in seams.intervals.values_mut() {
            merge(spans);
        }
        seams
    }

    pub(super) fn boundary(&self, d: &mut Drawing, id: Id, boundary: &[P2], mode: SlabEdges) {
        if self.intervals.is_empty() || self.intervals.range((id, 0)..=(id, usize::MAX)).next().is_none() {
            d.line(boundary, BY_CATEGORY, FAINT, true);
            return;
        }
        for (index, (a, b)) in geom::ring_edges(boundary).enumerate() {
            let spans = self.intervals.get(&(id, index)).map_or(&[][..], Vec::as_slice);
            pieces(a, b, spans, |start, end, adjacent| {
                if !adjacent {
                    d.line(&[start, end], BY_CATEGORY, FAINT, false);
                } else if mode == SlabEdges::Dashed {
                    // Both owners retain the edge for selection. The same
                    // dash origin prevents opposite strokes filling the gaps.
                    let line = if (start.0, start.1) < (end.0, end.1) { [start, end] } else { [end, start] };
                    d.dashed(&line, BY_CATEGORY, FAINT, false);
                }
            });
        }
    }
}

fn merge(spans: &mut Spans) {
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut n = 0;
    for i in 0..spans.len() {
        let (a, b) = spans[i];
        if n > 0 && a < spans[n - 1].1 {
            spans[n - 1].1 = spans[n - 1].1.max(b);
        } else {
            spans[n] = (a, b);
            n += 1;
        }
    }
    spans.truncate(n);
}

fn pieces(a: P2, b: P2, spans: &[(f64, f64)], mut draw: impl FnMut(P2, P2, bool)) {
    let at = |t: f64| a + (b - a) * t;
    let mut last = a;
    for &(lo, hi) in spans {
        if last.dist(at(lo)) > EPS {
            draw(last, at(lo), false);
        }
        draw(at(lo), at(hi), true);
        last = at(hi);
    }
    if last.dist(b) > EPS {
        draw(last, b, false);
    }
}

/// A visible piece of the underside after openings, voids and shafts.
pub(super) struct Soffit {
    ring: Vec<P2>,
    bounds: [f64; 4],
    plane: walls::Plane,
}

impl Soffit {
    pub(super) fn new(piece: &[P2], face: &[[f64; 3]]) -> Option<Self> {
        Some(Self { ring: piece.to_vec(), bounds: geom::ring_box(piece, EPS), plane: walls::Plane::of(face)? })
    }

    fn covers(&self, a: P2, b: P2, z: f64, spans: &mut Spans) {
        let [x, y, r, t] = self.bounds;
        if x > a.0.max(b.0) || y > a.1.max(b.1) || r < a.0.min(b.0) || t < a.1.min(b.1) {
            return;
        }
        let (h, k) = (self.plane.at(a) - z, self.plane.at(b) - z);
        if h.max(k) < -EPS {
            return;
        }
        let mut splits = vec![0., 1.];
        if h.min(k) < -EPS {
            splits.push((h + EPS) / (h - k));
        }
        for (u, v) in geom::ring_edges(&self.ring) {
            if let Some(f) = geom::crossing(a, b, u, v) {
                splits.push(f);
            }
            // A vertex hit can be missed by both proper crossings.
            if geom::dist_to_segment(u, a, b) <= EPS {
                splits.push(geom::param_on_segment(u, a, b));
            }
        }
        splits.sort_by(f64::total_cmp);
        for span in splits.windows(2) {
            let (lo, hi) = (span[0], span[1]);
            let p = a + (b - a) * ((lo + hi) * 0.5);
            if hi > lo && self.plane.at(p) >= z - EPS && geom::contains(&self.ring, p) {
                spans.push((lo, hi));
            }
        }
    }
}

pub(super) fn axis_only(m: &Model, id: Id, mode: BeamLines) -> bool {
    mode == BeamLines::Axes && matches!(m.elements.get(id),Some(Element::Beam(r)) if r.start.dist(r.end)>EPS)
}

pub(super) fn projected(d: &mut Drawing, o: &[P2], top: f64, soffits: &[Soffit]) {
    if soffits.is_empty() {
        d.line(o, BY_CATEGORY, INK, true);
        return;
    }
    for (a, b) in geom::ring_edges(o) {
        let mut spans = Vec::new();
        for s in soffits {
            s.covers(a, b, top, &mut spans);
        }
        merge(&mut spans);
        pieces(a, b, &spans, |start, end, hidden| {
            if hidden {
                d.dashed(&[start, end], BY_CATEGORY, INK, false);
            } else {
                d.line(&[start, end], BY_CATEGORY, INK, false);
            }
        });
    }
}

pub(super) fn hide_below(display: Construction, e: Option<&Element>) -> bool {
    match e {
        Some(Element::Beam(_)) => display.beam_hidden_under_slabs,
        Some(Element::Column(_) | Element::StructuralColumn(_)) => display.column_hidden_under_slabs,
        _ => false,
    }
}

/// The column's two local axes, limited by the actual section.
pub(super) fn axes(d: &mut Drawing, e: Option<&Element>, outline: &[P2]) {
    let Some(Element::Column(c) | Element::StructuralColumn(c)) = e else { return };
    let (sin, cos) = c.angle.to_radians().sin_cos();
    let x = P2(cos, sin);
    for u in [x, x.perp()] {
        let end = |v| geom::ray_hit(c.at, v, geom::ring_edges(outline));
        if let (Some(a), Some(b)) = (end(u), end(u * (-1.))) {
            d.line(&[a, b], BY_CATEGORY, FAINT, false);
        }
    }
}

pub(super) fn beam_axis(d: &mut Drawing, e: &Element, g: &crate::runs::Geom) {
    let pts = match e {
        Element::Beam(r) if r.plan_arc != 0. => {
            crate::curves::Curve::arc(r.start, r.end, r.plan_arc).points().into_iter().map(|p| d.view.px(p)).collect()
        }
        _ => [P2(g.a[0], g.a[1]), P2(g.b[0], g.b[1])].iter().map(|p| d.view.px(*p)).collect(),
    };
    let dash = d.dash(&[14., 5.]);
    d.stroke(pts, BY_CATEGORY, FAINT, dash, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Guid;
    use crate::model_options::Combination;
    use crate::render::{Prim, plan};
    use serde_json::json;

    fn lines(d: &Drawing, id: Id) -> (usize, usize) {
        let mut lines = (0, 0);
        for (p, owner) in d.prims.iter().zip(&d.owners) {
            if *owner == Some(id)
                && let Prim::Line { dash, .. } = p
            {
                if dash.is_some() {
                    lines.1 += 1;
                } else {
                    lines.0 += 1;
                }
            }
        }
        lines
    }

    fn set(m: &mut Model, view: Id, display: Construction) {
        let id = Guid::new();
        m.model_options.sets.insert(id, Combination { construction: display, ..Default::default() });
        crate::graphics::graphics_mut(m.elements.get_mut(view).unwrap()).unwrap().model_options_id = Some(id);
    }

    #[test]
    fn construction_display_separates_axes_stamps_and_outlines() {
        let mut m = Model::new("Studio");
        let view = m.levels()[0].0;
        let level = m.guid(view);
        let beam = m.insert(Element::Beam(
            serde_json::from_value(json!({
                "level":level,"type":"Beam 200 x 500","start":[0,0],"end":[2400,0],"offset":500
            }))
            .unwrap(),
        ));
        let column = m.insert(Element::StructuralColumn(
            serde_json::from_value(json!({
                "level":level,"type":"Concrete 300 x 300","at":[2000,1100],"height":3000,"angle":30
            }))
            .unwrap(),
        ));
        let cut = m.insert(Element::Beam(
            serde_json::from_value(json!({
                "level":level,"type":"Beam 200 x 500","start":[0,-1600],"end":[2400,-1600],"offset":1200
            }))
            .unwrap(),
        ));
        let room = m.insert(Element::Room(
            serde_json::from_value(json!({
                "level":level,"name":"Studio","number":"12","point":[500,1200]
            }))
            .unwrap(),
        ));
        let raw = plan(&m, view, 1280, 720);
        let (outline, axis) = lines(&raw, beam);
        assert!(outline > 0 && axis > 0);
        let count = |d: &Drawing| d.owners.iter().filter(|o| **o == Some(room)).count();
        let hidden = Construction { beam_lines: BeamLines::Axes, column_axes: true, zone_stamps: false, ..Default::default() };
        set(&mut m, view, hidden);
        let axes = plan(&m, view, 1280, 720);
        assert_eq!(lines(&axes, beam), (0, axis));
        assert_eq!(lines(&axes, cut), (0, axis));
        assert_eq!(lines(&axes, column).0, lines(&raw, column).0 + 2);
        assert!(count(&raw) > count(&axes));
        let m2 = Model::from_json(&m.to_json().unwrap()).unwrap();
        assert_eq!(lines(&plan(&m2, view, 1280, 720), beam), (0, axis));
        set(&mut m, view, Construction { beam_lines: BeamLines::Outlines, ..Default::default() });
        let outlines = plan(&m, view, 1280, 720);
        assert_eq!(lines(&outlines, beam), (outline, 0));
        assert_eq!(lines(&outlines, column), lines(&raw, column));
        assert_eq!(count(&outlines), count(&raw));
        assert_eq!(lines(&outlines, cut).1, 0);
        set(&mut m, view, Construction::default());
        let both = plan(&m, view, 1280, 720);
        let (outline, axis) = lines(&both, cut);
        assert!(outline > 0 && axis > 0);
    }

    #[test]
    fn construction_display_merges_only_matching_adjacent_floor_intervals() {
        let mut m = Model::new("Deck");
        let view = m.levels()[0].0;
        let floor = |boundary| -> Floor {
            serde_json::from_value(json!({
                "level":m.guid(view),"type":m.types.floor.keys().next().unwrap(),"boundary":boundary
            }))
            .unwrap()
        };
        let a = floor([[0, 0], [3000, 0], [3000, 2400], [0, 2400]]);
        let mut b = floor([[3000, 600], [4200, 600], [4200, 1800], [3000, 1800]]);
        let mode = SlabEdges::Dashed;
        let ab = |b: &Floor| Seams::find(&m, &[(1, &a, None), (2, b, None)], mode);
        let seams = ab(&b);
        assert_eq!(seams.intervals[&(1, 1)], [(0.25, 0.75)]);
        assert!(ab(&a).intervals.is_empty(), "copied on top, not adjacent");
        b.offset = 10.;
        assert!(ab(&b).intervals.is_empty());
        b.offset = 0.;
        let left = m.insert(Element::Floor(a));
        let right = m.insert(Element::Floor(b));
        let before = plan(&m, view, 800, 400);
        assert_eq!(lines(&before, left).1, 0);
        set(&mut m, view, Construction { slab_edges: mode, ..Default::default() });
        let dashed = plan(&m, view, 800, 400);
        assert!(lines(&dashed, left).1 > 0 && lines(&dashed, right).1 > 0);
        set(&mut m, view, Construction { slab_edges: SlabEdges::Hidden, ..Default::default() });
        let none = plan(&m, view, 800, 400);
        assert_eq!(lines(&none, left).1 + lines(&none, right).1, 0);
        assert!(lines(&none, left).0 > 0 && lines(&none, right).0 > 0);
        let right_guid = m.guid(right);
        crate::graphics::graphics_mut(m.elements.get_mut(view).unwrap())
            .unwrap()
            .elements
            .insert(right_guid, crate::graphics::Override { hidden: true, ..Default::default() });
        assert_eq!(lines(&plan(&m, view, 800, 400), left), lines(&before, left));
    }

    #[test]
    fn construction_display_hidden_lines_stop_at_holes_and_the_underside() {
        let mut spans = Vec::new();
        let cover = |a, b, z| {
            let ring = [P2(a, -3.), P2(b, -3.), P2(b, 3.), P2(a, 3.)];
            Soffit::new(&ring, &walls::Plane::flat(z).lift(&ring)).unwrap()
        };
        for s in [cover(10., 45., 12.), cover(35., 55., 12.), cover(65., 85., 12.), cover(85., 100., 8.)] {
            s.covers(P2(0., 0.), P2(100., 0.), 10., &mut spans);
        }
        merge(&mut spans);
        assert_eq!(spans.len(), 2);
        for ((lo, hi), (a, b)) in spans.into_iter().zip([(0.1, 0.55), (0.65, 0.85)]) {
            assert!((lo - a).abs() < EPS && (hi - b).abs() < EPS);
        }
    }
}
