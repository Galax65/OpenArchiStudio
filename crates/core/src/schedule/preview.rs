//! Small, vector-only catalogue pictures. Keep the outlines in local
//! coordinates, so moving a placed instance never moves it outside its cell.
use super::{Element, Id, Model};
use crate::view3d::{cross, dot, sub, unit};
use std::collections::BTreeMap;

pub fn is_preview(name: &str) -> bool {
    matches!(name, "Plan Symbol" | "Front Preview" | "Rear Preview" | "Axonometric Preview")
}

pub type Segment = [(f32, f32); 2];

fn outline(lines: &mut Vec<[[f64; 2]; 2]>, points: &[crate::geom::P2], closed: bool) {
    for (p, q) in points.iter().zip(points.iter().cycle().skip(1)).take(points.len().saturating_sub(usize::from(!closed))) {
        lines.push([[p.0, -p.1], [q.0, -q.1]]);
    }
}

fn mark(lines: &mut Vec<[[f64; 2]; 2]>, symbol: crate::object::Mark) {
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
        Mark::Label { .. } => (),
    }
}

/// Visible-facing edges, without coplanar triangulation seams, in a box
/// with its upper left corner at zero. Shared by the editor and paper output.
pub fn preview(m: &Model, id: Id, name: &str, width: f32, height: f32) -> Vec<Segment> {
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
                    mark(&mut lines, local);
                }
            }
            if lines.is_empty() { m.component_local_pieces(c) } else { Vec::new() }
        }
        Element::Door(_) | Element::Window(_) => {
            let (pieces, symbols) = m.opening_local(e).unwrap_or_default();
            if plan {
                for (symbol, _, _) in symbols {
                    mark(&mut lines, symbol);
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
                let (lo, hi) = mesh.iter().flatten().map(|p| p[2]).fold(
                    (f64::INFINITY, f64::NEG_INFINITY),
                    |(lo, hi), z| (lo.min(z), hi.max(z)),
                );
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
                if entry.1 && dot(entry.0, normal) > 0.99999 {
                    entry.1 = false;
                } else {
                    entry.1 = true;
                }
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
