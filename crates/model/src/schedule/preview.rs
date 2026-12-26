//! Small, vector-only catalogue pictures. Keep the outlines in local
//! coordinates, so moving a placed instance never moves it outside its cell.

use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::view3d::cross;
use crate::view3d::dot;
use crate::view3d::sub;
use crate::view3d::unit;
use std::collections::BTreeMap;

pub fn is_preview(name: &str) -> bool {
    matches!(name, "Plan Symbol" | "Front Preview" | "Rear Preview" | "Axonometric Preview")
}

pub type Segment = [(f32, f32); 2];

// A catalogue picture has no associated plan view. Lay out its paper labels at
// 1:100 before fitting the entire symbol, including its strokes, into the cell.
const PLAN_SCALE: f32 = 100.;

fn path(lines: &mut Vec<[[f64; 2]; 2]>, mut points: impl Iterator<Item = [f64; 2]>, closed: bool) {
    let Some(first) = points.next() else { return };
    let mut last = first;
    for point in points {
        lines.push([last, point]);
        last = point;
    }
    if closed {
        lines.push([last, first]);
    }
}

fn outline(lines: &mut Vec<[[f64; 2]; 2]>, points: &[crate::geom::P2], closed: bool) {
    path(lines, points.iter().map(|p| [p.0, -p.1]), closed);
}

fn mark(m: &Model, lines: &mut Vec<[[f64; 2]; 2]>, symbol: crate::object::Mark) {
    use crate::object::Mark;
    match symbol {
        Mark::Line(path) => outline(lines, &path, false),
        Mark::Fill { rings, .. } => {
            for r in rings {
                outline(lines, &r, true);
            }
        }
        Mark::Dot { centre, radius } => {
            let r: Vec<_> = (0..20)
                .map(|i| {
                    let a = std::f64::consts::TAU * f64::from(i) / 20.;
                    centre + crate::geom::P2(a.cos(), a.sin()) * radius
                })
                .collect();
            outline(lines, &r, true);
        }
        Mark::Label { at, ref text, .. } => {
            if text.is_empty() {
                return;
            }
            let anchor = (at.0 as f32, -at.1 as f32);
            let Some((t, layout, frame)) = crate::render::placed_label(m, &symbol, anchor, 1., PLAN_SCALE, 0.) else {
                for stroke in crate::render::symbol_lettering(&symbol) {
                    outline(lines, &stroke, false);
                }
                return;
            };
            let point = |p| {
                let (x, y) = frame.px(p);
                [f64::from(x), f64::from(y)]
            };
            let vertex = |(x, y): (f32, f32)| point((f64::from(x), f64::from(y)));
            let drawn = layout.drawn();
            for ring in drawn.fill.into_iter().flatten() {
                let close = ring.first() != ring.last();
                path(lines, ring.into_iter().map(vertex), close);
            }
            for (stroke, _) in drawn.strokes {
                path(lines, stroke.into_iter().map(vertex), false);
            }
            for (a, b) in drawn.underlines {
                lines.push([point(a), point(b)]);
            }
            if t.border {
                let [l, top, r, b] = layout.border_frame(&t);
                path(lines, [(l, top), (r, top), (r, b), (l, b)].into_iter().map(point), true);
            }
        }
        Mark::Mask(_) => (),
    }
}

/// Visible-facing edges, without coplanar triangulation seams, in a box
/// with its upper left corner at zero. Shared by the editor and paper output.
pub fn preview(m: &Model, id: Id, name: &str, width: f32, height: f32) -> Vec<Segment> {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return Vec::new();
    }
    let (u, v) = match name {
        "Plan Symbol" => ([1., 0., 0.], [0., 1., 0.]),
        "Front Preview" => ([1., 0., 0.], [0., 0., 1.]),
        "Rear Preview" => ([-1., 0., 0.], [0., 0., 1.]),
        "Axonometric Preview" => (unit([1., 1., 0.]), unit([-1., 1., 2.])),
        _ => return Vec::new(),
    };
    let back = cross(u, v);
    let Some(e) = m.elements.get(id) else { return Vec::new() };
    let mut lines = Vec::new();
    // Lettering alone must not replace the projected form of an object or the
    // void of an opening. Add the letters after finding the same outline as before.
    let mut labels = Vec::new();
    let mut collect = |lines: &mut Vec<_>, symbol| {
        if matches!(symbol, crate::object::Mark::Label { .. }) {
            labels.push(symbol);
        } else {
            mark(m, lines, symbol);
        }
    };
    let plan = name == "Plan Symbol";
    let parts = match e {
        Element::Component(c) => {
            if plan {
                let frame = m.component_placement(c);
                for (symbol, _) in m.component_marks(c) {
                    let local = symbol.map(|p| {
                        let d = [p.0 - frame.origin[0], p.1 - frame.origin[1], 0.];
                        crate::geom::P2(dot(d, frame.axes[0]), dot(d, frame.axes[1]))
                    });
                    collect(&mut lines, local);
                }
            }
            if lines.is_empty() { m.component_local_pieces(c) } else { Vec::new() }
        }
        Element::Door(_) | Element::Window(_) => {
            let (pieces, symbols) = m.opening_local(e).unwrap_or_default();
            if plan {
                for (symbol, _, _) in symbols {
                    collect(&mut lines, symbol);
                }
            }
            if lines.is_empty() { pieces } else { Vec::new() }
        }
        _ => return Vec::new(),
    };
    let mut meshes = Vec::new();
    for piece in parts {
        if plan && !piece.outline.is_empty() {
            for path in std::iter::once(&piece.outline).chain(&piece.holes) {
                outline(&mut lines, path, true);
            }
        } else {
            meshes.push(piece.tris);
        }
    }
    // A bare opening is described by the void it cuts, with no solid leaf
    // or frame. Keep the actual arch rather than its enclosing rectangle.
    if meshes.is_empty() && lines.is_empty() {
        meshes = m.opening_voids_local(e);
        if plan {
            // An empty opening has no leaf to draw. Slice the void across
            // the jambs instead of projecting every facet of a curved head.
            for mesh in &meshes {
                let (lo, hi) =
                    mesh.iter().flatten().map(|p| p[2]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if hi > lo {
                    for ring in crate::view3d::level_slice(mesh, lo + (hi - lo) * 0.01) {
                        outline(&mut lines, &ring, true);
                    }
                }
            }
            if !lines.is_empty() {
                meshes.clear();
            }
        }
    }
    for tris in meshes {
        let mut edges = BTreeMap::new();
        for [a, b, c] in tris {
            let normal = unit(cross(sub(b, a), sub(c, a)));
            if dot(normal, back) <= 1e-8 {
                continue;
            }
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let mut key = [p, q].map(|r| r.map(|x| (x * 1e4).round() as i64));
                key.sort();
                let entry = edges.entry(key).or_insert((normal, false, [p, q]));
                entry.1 = !(entry.1 && dot(entry.0, normal) > 0.99999);
            }
        }
        lines.extend(edges.into_values().filter(|x| x.1).map(|(_, _, edge)| edge.map(|p| [dot(p, u), -dot(p, v)])));
    }
    if lines.is_empty()
        && let Some(t) = m.opening_type(e)
    {
        let w = t.width;
        let h = if name == "Plan Symbol" { 0. } else { t.height };
        lines.extend([[[0., 0.], [w, 0.]], [[0., 0.], [0., h]], [[w, 0.], [w, h]], [[0., h], [w, h]]]);
    }
    for symbol in labels {
        mark(m, &mut lines, symbol);
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in lines.iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let scale = (f64::from(width) / (hi[0] - lo[0])).min(f64::from(height) / (hi[1] - lo[1]));
    if !scale.is_finite() || scale <= 0. {
        return Vec::new();
    }
    lines
        .into_iter()
        .map(|edge| {
            edge.map(|p| {
                (
                    width * 0.5 + ((p[0] - (lo[0] + hi[0]) * 0.5) * scale) as f32,
                    height * 0.5 + ((p[1] - (lo[1] + hi[1]) * 0.5) * scale) as f32,
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Align, LabelSize, Mark, ObjectDefinition, VAlign};
    use serde_json::json;

    fn caption() -> ObjectDefinition {
        serde_json::from_value(json!({
            "types":{"T":{}},
            "symbols":[{"text":{"at":[40,60],"height":2.5,"text_type":"Title","size_mode":"model",
                "align":"left","valign":"top","angle":0,"value":"АО","runs":[{"from":0,"to":1,"underline":true}]}}],
            "text_types":{"Title":{"font":crate::text::SANS,"size":5}}
        }))
        .unwrap()
    }

    fn edges(m: &Model, label: Mark) -> Vec<[[f64; 2]; 2]> {
        let mut lines = Vec::new();
        mark(m, &mut lines, label);
        lines
    }

    #[test]
    fn schedule_symbol_label_uses_the_printed_anchor_and_units() -> Result<(), &'static str> {
        let m = Model::new("Preview");
        let mut label = caption().symbol_mark(0, &Default::default(), None).unwrap().unwrap();
        let (_, shaped, ..) = crate::render::component_label(&m, &label).unwrap();
        let model = edges(&m, label.clone());
        assert!(model.len() > 10);
        let Mark::Label { align, layout, .. } = &mut label else {
            return Err("expected a label");
        };
        *align = Align::Right;
        layout.valign = VAlign::Bottom;
        layout.size = LabelSize::Paper;
        layout.angle = Some(90.);
        let paper = edges(&m, label.clone());
        assert_eq!(paper.len(), model.len());
        for (&[x, y], &[u, v]) in model.iter().flatten().zip(paper.iter().flatten()) {
            assert!((u - (40. + 100. * (y + 60. - shaped.height))).abs() < 0.002);
            assert!((v - (-60. - 100. * (x - 40. - shaped.width))).abs() < 0.002);
        }
        let Mark::Label { layout, .. } = &mut label else {
            return Err("expected a label");
        };
        layout.size = LabelSize::Type;
        let by_type = edges(&m, label);
        for (&[x, y], &[u, v]) in paper.iter().flatten().zip(by_type.iter().flatten()) {
            assert!((u - 40. - 2. * (x - 40.)).abs() < 0.002);
            assert!((v + 60. - 2. * (y + 60.)).abs() < 0.002);
        }
        Ok(())
    }

    #[test]
    fn schedule_symbol_label_keeps_outlines_underlines_border_and_untyped_strokes() -> Result<(), &'static str> {
        let m = Model::new("Preview");
        let mut label = caption().symbol_mark(0, &Default::default(), None).unwrap().unwrap();
        let underlined = edges(&m, label.clone());
        let Mark::Label { layout, .. } = &mut label else {
            return Err("expected a label");
        };
        layout.runs.clear();
        assert_eq!(edges(&m, label.clone()).len() + 1, underlined.len());
        let Mark::Label { layout, .. } = &mut label else {
            return Err("expected a label");
        };
        layout.own.as_mut().unwrap().border = true;
        assert_eq!(edges(&m, label.clone()).len(), underlined.len() + 3);
        let Mark::Label { layout, text, .. } = &mut label else {
            return Err("expected a label");
        };
        layout.own = None;
        layout.name = None;
        layout.angle = Some(30.);
        *text = "12".to_owned();
        let strokes = crate::render::symbol_lettering(&label);
        assert!(!strokes.is_empty());
        let mut expected = Vec::new();
        for stroke in strokes {
            outline(&mut expected, &stroke, false);
        }
        assert_eq!(edges(&m, label.clone()), expected);
        let Mark::Label { text, .. } = &mut label else {
            return Err("expected a label");
        };
        text.clear();
        assert!(edges(&m, label).is_empty());
        Ok(())
    }

    #[test]
    fn schedule_symbol_label_alone_fits_the_cell_in_local_coordinates() {
        let mut m = Model::new("Preview");
        let level = m.guid(m.levels()[0].0);
        m.objects.insert("Caption".into(), caption());
        let place = |m: &mut Model, at: [f64; 2], angle: f64| {
            let c = serde_json::from_value(json!({"object":"Caption","variant":"T","level":level,"at":at,"angle":angle})).unwrap();
            m.insert(Element::Component(c))
        };
        let a = place(&mut m, [0., 0.], 0.);
        let b = place(&mut m, [34000., -20000.], 90.);
        let first = preview(&m, a, "Plan Symbol", 120., 60.);
        let second = preview(&m, b, "Plan Symbol", 120., 60.);
        assert!(first.len() > 10);
        assert_eq!(first.len(), second.len());
        for (&(x, y), &(u, v)) in first.iter().flatten().zip(second.iter().flatten()) {
            assert!((-0.001..=120.001).contains(&x) && (-0.001..=60.001).contains(&y));
            assert!((x - u).abs() < 0.001 && (y - v).abs() < 0.001);
        }
        assert!(preview(&m, b, "Plan Symbol", 0., 60.).is_empty());
        assert!(preview(&m, b, "Front Preview", 120., 60.).is_empty());

        let mut data = serde_json::to_value(caption()).unwrap();
        data["forms"] = json!([{"profile":[[0,0],[1000,0],[1000,600],[0,600]],"from":0,"to":500}]);
        m.objects.insert("Caption".into(), serde_json::from_value(data).unwrap());
        let projected = preview(&m, a, "Plan Symbol", 120., 60.);
        assert!(projected.len() >= first.len() + 4);
        assert!(projected.iter().any(|[(x, _), (u, _)]| (x - u).abs() > 99.));
    }
}
