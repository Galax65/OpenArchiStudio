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

pub(super) fn sources<'a>(m: &'a Model, sc: &Schedule) -> Vec<(Id, &'a Element, Value)> {
    let mut contacts = Contacts::default();
    let mut faces = Vec::new();
    let mut areas = BTreeMap::<Id, Rows>::new();
    let combo = sc.contact_layers.and_then(|k| m.project_layers.catalogue.combinations.get(&k));
    for (&id, e) in m.elements.iter() {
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
            continue;
        }
        let participates = structure && combo.is_some_and(|c| !c.hidden.contains(&m.project_layer(id)));
        let selected = sc.filters.iter().all(|f| {
            let flag = match f.field.as_str() {
                "Opening" => opening,
                "Construction" => structure,
                _ => return true,
            };
            !matches!(f.op, super::Op::Equals) || f.value.as_bool() == Some(flag)
        });
        if !selected && !participates {
            continue;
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
                *areas.entry(id).or_default().entry((name.into(), name != part.material)).or_default() += area;
            }
            continue;
        }
        surfaces(m, id, e, |name, changed, t| {
            let Some(f) = Face::new(id, t) else { return };
            if participates {
                contacts.add(f);
            }
            if selected && !name.is_empty() {
                faces.push((id, (name.to_owned(), changed), f));
            }
        });
    }
    contacts.index();
    for (id, key, face) in faces {
        *areas.entry(id).or_default().entry(key).or_default() += contacts.area(face);
    }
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
