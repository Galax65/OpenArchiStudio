//! Finish quantities. Keep material identity even when several surfaces
//! use the same RGB, and group repeated patches only within one element.

use super::contacts::Contacts;
use super::contacts::Face;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::model::Schedule;
use crate::view3d::P3;
use crate::view3d::construction_faces;
use crate::view3d::shell_measures;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;

fn finish<'a>(m: &'a Model, name: &'a str) -> &'a str {
    m.materials.get(name).and_then(|v| v.building.as_ref()).map(|b| b.finish.as_str()).filter(|v| !v.is_empty()).unwrap_or(name)
}

pub(super) fn base<'a>(m: &'a Model, e: &'a Element, face: &str) -> &'a str {
    if let Some(t) = m.column_type(e) {
        return &t.material;
    }
    if let Some(t) = m.run_type(e) {
        return &t.material;
    }
    let Some((_, _, layers)) = crate::takeoff::layers_of(m, e) else { return "" };
    match face {
        "bottom" | "interior" => layers.last(),
        "top" | "exterior" => layers.first(),
        _ => layers.iter().find(|l| matches!(l.function, crate::model::Function::Structure)).or_else(|| layers.first()),
    }
    .map_or("", |v| v.material.as_str())
}

fn paint<'a>(e: &'a Element, key: &str, fallback: &'a str) -> &'a str {
    let v = e.params().and_then(|p| p.get(crate::paint::KEY));
    v.and_then(|v| v.get(key).or_else(|| v.get("all"))).and_then(Value::as_str).unwrap_or(fallback)
}

type Rows = BTreeMap<(String, bool), f64>;

fn construction(e: &Element) -> bool {
    matches!(
        e,
        Element::Wall(_)
            | Element::Roof(_)
            | Element::Shell(_)
            | Element::Morph(_)
            | Element::Floor(_)
            | Element::Column(_)
            | Element::StructuralColumn(_)
            | Element::Beam(_)
    )
}

fn surfaces(m: &Model, id: Id, e: &Element, mut push: impl FnMut(&str, bool, [P3; 3])) {
    if let Element::Component(c) = e {
        let placement = m.component_placement(c);
        for part in m.component_local_pieces(c) {
            let name = paint(e, "all", &part.material);
            for t in part.tris {
                push(name, name != part.material, t.map(|p| placement.place(p)));
            }
        }
        return;
    }
    if let Element::Morph(s) = e {
        for part in s.solids(m) {
            let name = paint(e, "all", &part.material);
            part.tris.into_iter().for_each(|t| push(name, name != part.material, t));
        }
        return;
    }
    for (face, t) in construction_faces(m, id, e) {
        let substrate = finish(m, base(m, e, face));
        let name = paint(e, face, substrate);
        push(name, !substrate.is_empty() && name != substrate, t);
    }
}

/// What one element's surfaces come to, before what lies against them is taken off.
#[derive(Default)]
struct Surfaces {
    /// Those already measured, of what is cut in its own frame.
    rows: Rows,
    /// Those to measure: their finishes, and the faces of each.
    finishes: Vec<(String, bool)>,
    faces: Vec<(usize, Face)>,
    /// Those that cover others.
    covers: Vec<Face>,
}

pub(super) fn sources<'a>(m: &'a Model, sc: &Schedule, among: Option<&super::rows::Among>) -> Vec<(Id, &'a Element, Value)> {
    let combo = sc.contact_layers.and_then(|k| m.project_layers.catalogue.combinations.get(&k));
    let measure = |(id, e): (Id, &Element)| {
        let mut own = Surfaces::default();
        let opening = matches!(e, Element::Door(_) | Element::Window(_));
        let structure = construction(e);
        if !opening
            && !structure
            && !matches!(
                e,
                Element::Component(_)
                    | Element::Ceiling(_)
                    | Element::Footing(_)
                    | Element::Stair(_)
                    | Element::Ramp(_)
                    | Element::Railing(_)
            )
        {
            return (id, own);
        }
        let participates = structure && combo.is_some_and(|c| !c.hidden.contains(&m.project_layer(id)));
        let selected = among.is_none_or(|a| a.ids.contains(&id))
            && sc.filters.iter().all(|f| {
                let flag = match f.field.as_str() {
                    "Opening" => opening,
                    "Construction" => structure,
                    _ => return true,
                };
                !matches!(f.op, super::Op::Equals) || f.value.as_bool() == Some(flag)
            });
        if !selected && !participates {
            return (id, own);
        }
        if opening || (!structure && matches!(e, Element::Component(_))) {
            // These library solids have already been cut in their own frame.
            let parts = match e {
                Element::Component(c) => m.component_local_pieces(c),
                _ => m.opening_local(e).unwrap_or_default().0,
            };
            for part in parts {
                let name = paint(e, "all", &part.material);
                if name.is_empty() {
                    continue;
                }
                let area = shell_measures(&part.tris, None).0;
                *own.rows.entry((name.into(), name != part.material)).or_default() += area;
            }
            return (id, own);
        }
        surfaces(m, id, e, |name, changed, t| {
            let Some(f) = Face::new(id, t) else { return };
            if participates {
                own.covers.push(f);
            }
            if selected && !name.is_empty() {
                let known = own.finishes.iter().position(|(n, c)| n == name && *c == changed);
                let k = known.unwrap_or_else(|| {
                    own.finishes.push((name.to_owned(), changed));
                    own.finishes.len() - 1
                });
                own.faces.push((k, f));
            }
        });
        (id, own)
    };
    // What lies against some of the elements is near them.
    let all = super::rows::elements(m, among.map(|a| if combo.is_some() { &a.round } else { &a.ids }));
    let mut measured = super::rows::each(all, measure);
    let mut contacts = Contacts::default();
    for (_, own) in &mut measured {
        std::mem::take(&mut own.covers).into_iter().for_each(|f| contacts.add(f));
    }
    contacts.index();
    let areas = super::rows::each(measured, |(id, mut own)| {
        let mut sums = vec![0.; own.finishes.len()];
        for (k, face) in own.faces {
            sums[k] += contacts.area(face);
        }
        own.rows.extend(own.finishes.into_iter().zip(sums));
        (id, own.rows)
    });
    let mut out = Vec::new();
    for (id, rows) in areas {
        let Some(e) = m.elements.get(id) else { continue };
        let mark = super::inventory::mark(e);
        for ((name, changed), area) in rows {
            if area <= 1e-6 {
                continue;
            }
            let mat = m.materials.get(&name);
            let rgb = mat.map(|m| m.color);
            let swatch = rgb.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"));
            let channels = rgb.map(|[r, g, b]| format!("{r}, {g}, {b}"));
            let pattern = mat.and_then(|m| m.surface_pattern.as_ref());
            out.push((
                id,
                e,
                json!({
                    "id": id, "mark": mark, "level": m.level_of(e), "category": e.category(),
                    "finish": name, "changed": changed, "area_m2": area / 1e6,
                    "rgb": channels, "swatch": swatch, "pattern": pattern,
                    "opening": matches!(e, Element::Door(_) | Element::Window(_)),
                    "construction": construction(e),
                }),
            ));
        }
    }
    out
}
