//! A section line and each face of a 3D clipping box cut the same model.
//! Keep the material of the cut independent of the paint on the exterior.

use super::BoxGrid;
use super::cut_edges_by;
use crate::geom::P2;
use crate::graphics::Look;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::view3d;
use crate::walls;

struct Construction<'a> {
    group: (Id, u32),
    material: Option<&'a str>,
    priority: (u16, u8),
    weight: f64,
}

fn construction<'a>(m: &'a Model, look: &Look, pens: u32, owner: Id, layer: Option<usize>) -> Construction<'a> {
    let skin = |kind, name: &str| {
        let layers = m.type_layers(kind, name);
        let index = layer.or_else(|| (layers.len() == 1).then_some(0))?;
        Some(layers.get(index)?.material.as_str())
    };
    let (material, rank) = match m.elements.get(owner) {
        Some(Element::Wall(w)) => (skin("wall", &w.type_name), 1),
        Some(Element::Floor(f)) => (skin("floor", &f.type_name), 2),
        Some(Element::Ceiling(c)) => (skin("ceiling", &c.type_name), 2),
        Some(Element::Shell(s)) => (skin("shell", &s.type_name), 2),
        Some(Element::Morph(s)) => (Some(s.material.as_str()), 2),
        Some(e @ Element::Beam(_)) => (m.run_type(e).map(|t| t.material.as_str()), 3),
        Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) => (m.column_type(e).map(|t| t.material.as_str()), 4),
        _ => (None, 0),
    };
    let material = material.filter(|name| !name.is_empty());
    let priority = material.and_then(|k| m.materials.get(k)?.building.as_ref()).map_or(0, |b| b.priority);
    let weight = m.element_pen(owner).and_then(|i| m.pen_sets.sets.get(&pens)?.entry(i)).map_or(0., |p| p.mm);
    Construction { group: view3d::junction(look, owner, view3d::construction(m, owner)), material, priority: (priority, rank), weight }
}

pub(crate) struct Section {
    pub pieces: Vec<(Id, Option<usize>, Vec<P2>)>,
    pub edges: Vec<(Id, Vec<Vec<P2>>)>,
}

/// The source index keeps the solid for hatch placement. Separate
/// panes can belong to one opening, even in a cut through its leaves.
pub(crate) struct Cut {
    pub owner: Id,
    pub source: Option<(usize, Option<usize>)>,
    pub pane: u32,
    /// Of a wall drawn in layers that meet others' ([`crate::view3d::layered_at`]): between two such there is no outline, only the
    /// lines of their layers.
    pub flush: bool,
    pub ring: Vec<P2>,
}

pub(crate) fn resolve(m: &Model, look: &Look, pens: u32, pieces: impl IntoIterator<Item = Cut>, reach: f64) -> Section {
    let input: Vec<_> = pieces.into_iter().collect();
    let keys: Vec<_> = input.iter().map(|p| construction(m, look, pens, p.owner, p.source.and_then(|s| s.1))).collect();
    let boxes: Vec<_> = input
        .iter()
        .map(|Cut { ring, .. }| {
            ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(a, b), p| {
                (P2(a.0.min(p.0), a.1.min(p.1)), P2(b.0.max(p.0), b.1.max(p.1)))
            })
        })
        .collect();
    let grid = BoxGrid::new(&boxes, 0.);
    let mut source = Vec::new();
    let mut outlines = Vec::new();
    for (i, Cut { owner, ring, .. }) in input.iter().enumerate() {
        let mut parts = vec![ring.clone()];
        let a = &keys[i];
        for j in grid.near(i) {
            let b = &keys[j];
            if a.group != b.group
                || *owner == input[j].owner
                || (a.priority, *owner) >= (b.priority, input[j].owner)
                || a.material.is_none()
                || b.material.is_none()
            {
                continue;
            }
            let ((lo, hi), (p, q)) = (boxes[i], boxes[j]);
            if hi.0.min(q.0) - lo.0.max(p.0) <= 0.01 || hi.1.min(q.1) - lo.1.max(p.1) <= 0.01 {
                continue;
            }
            // Existing linked voids have already been applied in model space.
            parts = walls::subtract_hole(&parts, &input[j].ring, true);
            if parts.is_empty() {
                break;
            }
        }
        for piece in parts {
            source.push(i);
            outlines.push((*owner, piece));
        }
    }
    let edges = cut_edges_by(&outlines, reach, &|_| true, 0.01, &|i, j| {
        let (a, b) = (&keys[source[i]], &keys[source[j]]);
        if a.group != b.group {
            return false;
        }
        if input[source[i]].flush && input[source[j]].flush {
            return true;
        }
        let (id, other) = (outlines[i].0, outlines[j].0);
        if input[source[i]].pane == input[source[j]].pane && a.material == b.material && (a.material.is_some() || id == other) {
            return true;
        }
        // All boundaries here are solid. Prefer the heavier cut pen,
        // then a stable owner to draw a shared line only once.
        (a.weight, id, source[i]) < (b.weight, other, source[j])
    });
    let pieces = outlines.into_iter().zip(source).map(|((id, ring), i)| (id, input[i].source.map(|s| s.0), ring)).collect();
    Section { pieces, edges }
}
