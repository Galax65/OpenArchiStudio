//! A material schedule keeps a separate row for each physical layer or
//! profile skin. Every row still selects its original element.

use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::quantities::section;
use serde_json::Value;
use serde_json::json;

pub(super) fn sources(m: &Model) -> Vec<(Id, &Element, Value)> {
    let mut out = Vec::new();
    for (&id, e) in m.elements.iter() {
        let mut push = |material: &str, thickness: f64, area: f64, volume: f64| {
            let mat = m.materials.get(material);
            let code = mat.and_then(|m| m.building.as_ref()).map(|b| &b.code);
            let pattern = mat.and_then(|m| m.cut_pattern.as_ref());
            let book = &m.project_layers;
            let layer = book.members.get(&m.guid(id)).and_then(|k| book.catalogue.layers.get(k)).map(|l| &l.name);
            let mark = e.params().and_then(|p| p.get("Element ID"));
            let level = m.level_of(e);
            out.push((
                id,
                e,
                json!({
                    "id": id, "mark": mark, "level": level, "category": e.category(), "layer": layer,
                    "material": material, "code": code, "cut_pattern": pattern,
                    "thickness": thickness, "area_m2": area / 1e6, "volume_m3": volume / 1e9
                }),
            ));
        };
        match e {
            Element::Wall(w) if m.types.wall.get(&w.type_name).is_some_and(|ty| ty.wall_section.is_some()) => {
                let Some(profile) = m.types.wall.get(&w.type_name).and_then(|ty| ty.wall_section.as_ref()) else { continue };
                let (lo, hi) = profile.bounds();
                let mut volumes = vec![0.; profile.skins.len()];
                for prism in crate::walls::prisms(m, id, true) {
                    if let Some(i) = prism.section_skin {
                        volumes[i] += crate::walls::prism_volume(&prism);
                    }
                }
                for (skin, volume) in profile.skins.iter().zip(volumes) {
                    let min = skin.outline.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
                    let max = skin.outline.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                    let width = (max - min) * m.thickness(w) / (hi.0 - lo.0);
                    if width > 0. {
                        push(skin.material.as_deref().unwrap_or_default(), width, volume / width, volume);
                    }
                }
            }
            Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) => {
                let Some(t) = m.column_type(e) else { continue };
                let (a, _) = section(t.width, t.depth, t.round, t.profile.as_ref());
                let (lo, hi) = m.column_span(e);
                let cut = crate::walls::column_after_contacts(m, id, e, None);
                let uncut = cut.is_none();
                let prisms = cut.unwrap_or_else(|| crate::walls::column_prisms(m, e));
                let volume =
                    if uncut && prisms.is_empty() { a * (hi - lo).max(0.) } else { prisms.iter().map(crate::walls::prism_volume).sum() };
                push(&t.material, t.width, a, volume);
            }
            Element::Beam(_) => {
                let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) else { continue };
                let (a, _) = section(g.width, g.depth, g.round, t.profile.as_ref());
                push(&t.material, g.width, a, a * g.length());
            }
            Element::Morph(s) => {
                let Some(q) = m.quantities(id) else { continue };
                push(&s.material, 0., q.areas.net, q.volume);
            }
            _ => {
                let Some((_, _, layers)) = crate::takeoff::layers_of(m, e) else { continue };
                if layers.is_empty() {
                    continue;
                }
                let Some(q) = m.quantities(id) else { continue };
                let depth = layers.iter().map(|l| l.thickness).sum::<f64>();
                let bent = if let Element::Shell(s) = e { s.layer_volumes(m, layers.len()) } else { Vec::new() };
                for (k, layer) in layers.iter().enumerate() {
                    let even = if depth > 0. { q.volume * layer.thickness / depth } else { 0. };
                    let volume = bent.get(k).copied().unwrap_or(even);
                    push(&layer.material, layer.thickness, q.areas.net, volume);
                }
            }
        }
    }
    out
}
