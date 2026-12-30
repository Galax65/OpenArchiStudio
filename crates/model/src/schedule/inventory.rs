//! A mixed inventory uses the same units as single-category schedules.
//! A blank cell is not a measured zero. Category-specific properties can
//! be repeated alongside common ones without reevaluating the geometry.

use super::Faces;
use super::From;
use super::Kind;
use super::Own;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::model::Schedule;
use crate::view3d::construction_faces;
use crate::view3d::shell_measures;
use serde_json::Value;
use serde_json::json;

pub const ROLE: &str = "Component Role";

pub(super) const FIELDS: &[Own] = &[
    ("Category", Kind::Text, From::Inventory("", "category")),
    ("Mark", Kind::Text, From::Inventory("", "mark")),
    ("Height", Kind::Length, From::Inventory("", "height")),
    ("Width", Kind::Length, From::Inventory("", "width")),
    ("Thickness", Kind::Length, From::Inventory("", "thickness")),
    ("Wall Reference Length", Kind::Length, From::Inventory("wall", "length")),
    ("Sill", Kind::Length, From::Inventory("insert", "sill")),
    ("Wall Inside Angle", Kind::Number, From::Inventory("wall", "inclination")),
    ("Roof Pitch", Kind::Number, From::Inventory("roof", "inclination")),
    ("Roof Top Area", Kind::Area, From::Inventory("roof", "area")),
    ("Shell Reference Area", Kind::Area, From::Inventory("shell", "reference")),
    ("Core Width", Kind::Length, From::Inventory("column", "width")),
    ("Core Depth", Kind::Length, From::Inventory("column", "depth")),
    ("Column Angle", Kind::Number, From::Inventory("column", "inclination")),
    ("Object Length", Kind::Length, From::Inventory("object", "length")),
    ("Curtain Wall Angle", Kind::Number, From::Inventory("curtain", "inclination")),
    ("Room Area", Kind::Area, From::Inventory("room", "area")),
    ("Beam Left Length", Kind::Length, From::Inventory("beam", "length")),
    ("Beam Angle", Kind::Number, From::Inventory("beam", "inclination")),
    ("Surface Area", Kind::Area, From::Inventory("", "area")),
    ("Net Volume", Kind::Volume, From::Inventory("", "volume")),
    ("Material Reference", Kind::Text, From::Inventory("", "material")),
    ("Opening Height", Kind::Length, From::Inventory("insert", "height")),
    ("Opening Width", Kind::Length, From::Inventory("insert", "width")),
    ("Wall Height", Kind::Length, From::Inventory("wall", "height")),
    ("Wall Thickness", Kind::Length, From::Inventory("wall", "thickness")),
    ("Wall Material", Kind::Text, From::Inventory("wall", "material")),
    ("Skylight Height", Kind::Length, From::Inventory("skylight", "height")),
    ("Skylight Width", Kind::Length, From::Inventory("skylight", "width")),
    ("Roof Thickness", Kind::Length, From::Inventory("roof", "thickness")),
    ("Roof Material", Kind::Text, From::Inventory("roof", "material")),
    ("Shell Thickness", Kind::Length, From::Inventory("shell", "thickness")),
    ("Conditional Shell Volume", Kind::Volume, From::Inventory("shell", "conditional")),
    ("Shell Material", Kind::Text, From::Inventory("shell", "material")),
    ("Column Material", Kind::Text, From::Inventory("column", "material")),
    ("Column Height", Kind::Length, From::Inventory("column", "height")),
    ("Floor Thickness", Kind::Length, From::Inventory("floor", "thickness")),
    ("Floor Material", Kind::Text, From::Inventory("floor", "material")),
    ("Floor Volume", Kind::Volume, From::Inventory("floor", "volume")),
    ("Floor Top Area", Kind::Area, From::Inventory("floor", "area")),
    ("Terrain Top Area", Kind::Area, From::Inventory("toposolid", "area")),
    ("Terrain Volume", Kind::Volume, From::Inventory("toposolid", "volume")),
    ("Curtain Wall Height", Kind::Length, From::Inventory("curtain", "height")),
    ("Curtain Wall Thickness", Kind::Length, From::Inventory("curtain", "thickness")),
    ("Room Height", Kind::Length, From::Inventory("room", "height")),
    ("Room Volume", Kind::Volume, From::Inventory("room", "volume")),
    ("Object Height", Kind::Length, From::Inventory("object", "height")),
    ("Object Width", Kind::Length, From::Inventory("object", "width")),
    ("Freeform Surface Area", Kind::Area, From::Inventory("morph", "area")),
    ("Freeform Plan Area", Kind::Area, From::Inventory("morph", "plan")),
    ("Freeform Volume", Kind::Volume, From::Inventory("morph", "volume")),
    ("Beam Height", Kind::Length, From::Inventory("beam", "height")),
    ("Beam Material", Kind::Text, From::Inventory("beam", "material")),
    ("Frame Length", Kind::Length, From::Inventory("mullion", "length")),
    ("Frame Width", Kind::Length, From::Inventory("mullion", "width")),
    ("Frame Depth", Kind::Length, From::Inventory("mullion", "depth")),
    ("Frame Angle", Kind::Number, From::Inventory("mullion", "inclination")),
    ("Panel Height", Kind::Length, From::Inventory("curtainpanel", "height")),
    ("Panel Width", Kind::Length, From::Inventory("curtainpanel", "width")),
    ("Panel Thickness", Kind::Length, From::Inventory("curtainpanel", "thickness")),
    ("Panel Angle", Kind::Number, From::Inventory("curtainpanel", "inclination")),
    super::LEVEL,
    super::COUNT,
];

pub(super) fn role(e: &Element) -> &str {
    match e {
        Element::Component(_) => e.params().and_then(|p| p.get(ROLE)).and_then(Value::as_str).unwrap_or("object"),
        Element::Door(_) | Element::Window(_) => "insert",
        Element::StructuralColumn(_) => "column",
        _ => e.category(),
    }
}

pub(super) fn mark(e: &Element) -> Value {
    match e {
        Element::Door(o) | Element::Window(o) if !o.mark.is_empty() => Value::String(o.mark.clone()),
        _ => e.params().and_then(|p| p.get("Element ID")).cloned().unwrap_or(Value::Null),
    }
}

fn category(e: &Element) -> &'static str {
    match e {
        Element::Wall(_) => "Wall",
        Element::Column(_) | Element::StructuralColumn(_) => "Column",
        Element::Beam(_) => "Beam",
        Element::Floor(_) => "Floor",
        Element::Roof(_) => "Roof",
        Element::Shell(_) => "Shell",
        Element::Window(_) => "Window",
        Element::Door(_) => "Door",
        Element::Stair(_) => "Stair",
        Element::Railing(_) => "Railing",
        Element::Ceiling(_) => "Ceiling",
        Element::Ramp(_) => "Ramp",
        Element::Footing(_) => "Footing",
        Element::Toposolid(_) => "Toposolid",
        Element::Room(_) => "Room",
        _ => match role(e) {
            "morph" => "Freeform",
            "void" => "Opening",
            _ => "Object",
        },
    }
}

fn material(m: &Model, e: &Element) -> Value {
    let name = super::finishes::base(m, e, "");
    if let Some(index) = m.materials.get(name).and_then(|mat| mat.building.as_ref()).and_then(|b| b.source_index) {
        return Value::String(index.to_string());
    }
    if name.is_empty() { Value::Null } else { Value::String(name.into()) }
}

/// The editable cutter may start outside the host. Measure only its
/// contact with the wall, including the back of a recess.
fn opening_measures(m: &Model, opening: Id, c: &crate::model::Component) -> Option<(f64, f64)> {
    use crate::hosting::HostRef;
    use crate::view3d::{cross, dot, sub};
    let HostRef::Face { element, .. } = c.host.as_ref()?.host else { return None };
    let id = m.elements.id(element)?;
    m.wall(id)?;
    let voids = m.face_voids(c);
    // Each imported rectangular opening has one void. Do not double
    // count a custom object's overlapping voids.
    let [cut] = voids.as_slice() else { return None };
    let origin = cut.first()?[0];
    let local = |tri: &[crate::view3d::P3; 3]| tri.map(|p| sub(p, origin));
    let cut = cut.iter().map(local).collect::<Vec<_>>();
    let mut meter = crate::csg::Meter::default();
    let (mut area, mut volume) = (0., 0.);
    let siblings = m.hosted_voids(id);
    let at = siblings.iter().position(|(key, _)| *key == opening)?;
    let others: Vec<_> = siblings
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .flat_map(|(i, (_, voids))| voids.iter().map(move |v| (i < at, v.iter().map(local).collect::<Vec<_>>())))
        .collect();
    // Each opening is measured against its unperforated host. Another
    // door in the same position must not consume this opening's volume.
    for prism in crate::walls::opening_host(m, id) {
        let body = crate::view3d::wall_prism(m, id, prism);
        let solid = body.triangles().iter().map(local).collect::<Vec<_>>();
        let mut contact = Vec::new();
        let mut inside = crate::csg::intersection(&solid, &cut, &mut meter, |[a, b, c]| {
            let n = cross(sub(b, a), sub(c, a));
            // A cutter may end flush with a face. Coplanar outer wall
            // triangles contribute no new reveal to the opening.
            let p = crate::view3d::mul(crate::view3d::add(crate::view3d::add(a, b), c), 1. / 3.);
            let flush = solid.iter().any(|&[x, y, z]| {
                let v = cross(sub(y, x), sub(z, x));
                let norm = dot(v, v);
                if norm < 1e-14 || dot(sub(p, x), v).powi(2) > 1e-8 * norm || dot(n, v).powi(2) < (1. - 1e-9) * norm * dot(n, n) {
                    return false;
                }
                [(x, y), (y, z), (z, x)].iter().all(|&(i, j)| dot(v, cross(sub(j, i), sub(p, i))) >= -1e-8 * norm)
            });
            if !flush {
                contact.push([a, b, c]);
            }
        })
        .ok()?;
        if inside.is_empty() {
            continue;
        }
        // A crossing opening interrupts both reveals. Where cuts share a
        // coplanar surface, the first opening owns it and the common volume.
        for (prior, cutter) in &others {
            if *prior {
                inside = crate::csg::subtract(&inside, cutter, &mut meter).ok()?;
                if inside.is_empty() {
                    break;
                }
            }
            contact = crate::csg::exposed_faces(contact, cutter, &mut meter, *prior).ok()?;
        }
        let (_, v, _) = shell_measures(&inside, None);
        if v > 1e-6 {
            area += contact
                .iter()
                .map(|&[a, b, c]| {
                    let n = cross(sub(b, a), sub(c, a));
                    dot(n, n).sqrt() / 2.
                })
                .sum::<f64>();
            volume += v;
        }
    }
    // A flush void can lose a thin film where the host's local frame
    // and the sketch were rounded independently. Keep the nominal volume
    // if the discrepancy is below 0.0001 mm over a face of the opening.
    let (surface, nominal, _) = shell_measures(&cut, None);
    if volume > 0. && (volume - nominal).abs() <= surface * 0.00005 {
        volume = nominal;
    }
    Some((area / 1e6, volume / 1e9))
}

/// What a door's or a window's own bodies measure, where some of them count by their faces alone.
fn glazed_measures(m: &Model, o: &crate::model::Opening) -> Option<(f64, f64)> {
    let def = m.objects.get(o.object.as_ref()?)?;
    let values = def.values_in(&o.type_name, &o.params, m.opening_depth_at(m.wall(o.host)?, o.offset)).ok()?;
    // An open surface must not close a volume against another part's
    // origin. Measure the solids independently, even after a cut.
    // Permission to collapse to a face does not make every instance a sheet.
    // Keep measuring ordinary solid openings by the same construction faces.
    let needs_parts = |f: &crate::object::Form| {
        if f.no_volume || f.open_sweep() {
            return true;
        }
        if !f.allow_surface {
            return false;
        }
        f.faceted()
            || !matches!((crate::object::worth(&f.from,&values),crate::object::worth(&f.to,&values)),
            (Ok(from),Ok(to)) if from != to)
    };
    if def.nested.is_empty() && !def.forms.iter().any(needs_parts) {
        return None;
    }
    let (mut area, mut volume) = (0., 0.);
    for part in def.pieces(&values).ok()? {
        let (surface, solid, _) = shell_measures(&part.tris, None);
        area += surface;
        if part.fills() {
            volume += solid;
        }
    }
    Some((area / 1e6, volume / 1e9))
}

fn measures(m: &Model, id: Id, e: &Element, j: &mut Value) {
    match e {
        Element::Window(o) | Element::Door(o) if let Some((area, volume)) = glazed_measures(m, o) => {
            j["area"] = json!(area);
            j["volume"] = json!(volume);
        }
        Element::Component(c) if role(e) == "void" => {
            if let Some((area, volume)) = opening_measures(m, id, c) {
                j["area"] = json!(area);
                j["volume"] = json!(volume);
            }
        }
        Element::Component(_) | Element::Floor(_) | Element::Toposolid(_) => {
            let faces = Faces::of(m, id, e);
            if let Element::Toposolid(t) = e {
                j["volume"] = json!(m.toposolid_volume(t) / 1e9);
            } else {
                j["volume"] = faces.value(m, "Net Volume");
            }
            j["area"] = faces.value(m, if matches!(e, Element::Component(_)) { "Surface Area" } else { "Top Surface Area" });
        }
        Element::Morph(s) => {
            // The inventory lists one boundary, even when it has several
            // disconnected shells. A skin leaves that boundary open. Use
            // the bodies here, as splitting a solid by finish also makes
            // open surfaces. Modelling tools can still measure its solids.
            let (mut area, mut volume) = (0., 0.);
            let mut open = false;
            for part in s.body_in(m).iter().filter(|p| !p.tris.is_empty()) {
                let (surface, net, _) = shell_measures(&part.tris, None);
                area += surface;
                open |= part.surface;
                if part.fills() {
                    volume += net;
                }
            }
            j["volume"] = json!(if open { 0. } else { volume / 1e9 });
            j["area"] = json!(area / 1e6);
        }
        Element::Shell(s) => {
            j["volume"] = json!(s.volume(m) / 1e9);
            j["area"] = json!(s.reference_area(m).map(|a| a / 1e6));
        }
        Element::Roof(_) | Element::Wall(_) => {
            if let Some(q) = m.quantities(id) {
                j["area"] = json!(q.areas.net / 1e6);
                j["volume"] = json!(q.volume / 1e9);
            }
        }
        _ => {
            let triangles: Vec<_> = construction_faces(m, id, e).into_iter().map(|(_, tri)| tri).collect();
            if triangles.is_empty()
                && let Element::Door(o) | Element::Window(o) = e
                && let Some(wall) = m.wall(o.host)
                && let Some(object) = o.object.as_ref().and_then(|name| m.objects.get(name))
                && let Ok(values) = object.values_in(&o.type_name, &o.params, m.opening_depth_at(wall, o.offset))
                && let Ok(d) = m.opening_dims(e)
            {
                // A bare hole has no body. Its reveals count where its object says so.
                let reveals = matches!(values.get("Measure Reveals"), Some(crate::object::Val::Number(n)) if *n != 0.);
                let area = if reveals { 2. * (d.width + d.height) * m.opening_depth_at(wall, o.offset) } else { 0. };
                j["area"] = json!(area / 1e6);
                j["volume"] = json!(0.);
            } else if triangles.is_empty()
                && e.column().is_some()
                && crate::walls::column_after_contacts(m, id, e, None).is_some_and(|body| body.is_empty())
            {
                j["area"] = json!(0.);
                j["volume"] = json!(0.);
            } else if !triangles.is_empty() {
                let (mut area, volume, _) = shell_measures(&triangles, None);
                if matches!(e, Element::Column(_) | Element::StructuralColumn(_)) {
                    // Column cladding wraps the shaft. End faces contribute
                    // to the enclosed volume but not the lateral area.
                    use crate::view3d::{cross, dot, sub};
                    area = triangles
                        .iter()
                        .map(|&[a, b, c]| {
                            let n = cross(sub(b, a), sub(c, a));
                            let len = dot(n, n).sqrt();
                            if n[2].abs() <= 1e-8 * len { len / 2. } else { 0. }
                        })
                        .sum();
                }
                if !matches!(e, Element::Stair(_) | Element::Railing(_)) {
                    j["area"] = json!(area / 1e6);
                }
                j["volume"] = json!(volume / 1e9);
            }
        }
    }
}

fn dimensions(m: &Model, id: Id, e: &Element, j: &mut Value) {
    match e {
        Element::Wall(w) => {
            j["height"] = json!(m.top_z(w) - m.base_z(w));
            j["length"] = json!(w.axis().length());
            if let Some(t) = m.types.wall.get(&w.type_name) {
                j["thickness"] = json!(t.thickness);
                j["width"] = json!(t.thickness);
            }
            j["inclination"] = json!(90.);
        }
        Element::Floor(f) => j["thickness"] = json!(m.floor_depth(f)),
        Element::Shell(s) => j["thickness"] = json!(m.shell_thickness(s)),
        // A freeform body's Z span is a geometric bound. Its inventory
        // has no nominal Height, even for an extrusion.
        Element::Morph(_) => (),
        Element::Roof(r) => {
            j["inclination"] = json!(r.slope);
            if let Some(t) = m.types.roof.get(&r.type_name) {
                j["thickness"] = json!(t.thickness);
            }
        }
        Element::Column(_) | Element::StructuralColumn(_) => {
            let (low, high) = m.column_span(e);
            j["height"] = json!(high - low);
            if let Some(t) = m.column_type(e) {
                j["width"] = json!(t.width);
                j["depth"] = json!(t.depth);
                if !t.steps.is_empty() {
                    j["steps"] = json!(t.steps);
                }
            }
            j["inclination"] = json!(90.);
        }
        Element::Beam(_) => {
            if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                j["width"] = json!(t.width);
                j["height"] = json!(t.depth);
                let length = g.length();
                j["length"] = json!(length);
                if length > 0. && (g.half_angle == 0.0 || g.in_plan) {
                    j["inclination"] = json!(((g.b[2] - g.a[2]) / length).clamp(-1., 1.).asin().to_degrees());
                }
            }
        }
        Element::Door(o) | Element::Window(o) => {
            if let Ok(t) = m.opening_dims(e) {
                j["width"] = json!(t.width);
                j["height"] = json!(t.height);
                j["sill"] = json!(o.sill);
            }
        }
        Element::Component(c) => match role(e) {
            "object" => {
                if let Some(v) = m.objects.get(&c.object).and_then(|o| o.values(&c.type_name, &c.params).ok()) {
                    let values = crate::commands::values_json(v);
                    for (axis, k) in ["length", "width", "height"].into_iter().enumerate() {
                        j[k] = super::nominal(m, Some(id), &values, axis);
                    }
                }
            }
            "void" => {
                if let Some(v) = m.objects.get(&c.object).and_then(|o| o.values(&c.type_name, &c.params).ok()) {
                    let values = crate::commands::values_json(v);
                    j["width"] = values["Width"].clone();
                    j["height"] = values["Height"].clone();
                }
            }
            _ => (),
        },
        Element::Stair(s) => {
            let (lo, hi) = m.stair_span(s);
            j["height"] = json!(hi - lo);
        }
        Element::Railing(r) => j["height"] = json!(m.types.railing.get(&r.type_name).map(crate::railings::height)),
        _ => (),
    }
    if j["height"].is_null() && !j["thickness"].is_null() {
        j["height"] = j["thickness"].clone();
    }
}

pub(super) fn sources<'a>(m: &'a Model, sc: &Schedule, among: Option<&super::rows::Among>) -> Vec<(Id, &'a Element, Value)> {
    let names = sc.fields.iter().map(|f| &f.name).chain(sc.filters.iter().map(|f| &f.field)).chain(sc.sort.iter().map(|s| &s.field));
    let measure = sc.fields.iter().any(|f| f.formula.is_some())
        || names
            .into_iter()
            .any(|n| FIELDS.iter().any(|(name, _, from)| n == name && matches!(from, From::Inventory(_, "area" | "volume"))));
    let one = |(id, e): (Id, &'a Element)| {
        if !matches!(
            e,
            Element::Wall(_)
                | Element::Column(_)
                | Element::StructuralColumn(_)
                | Element::Beam(_)
                | Element::Floor(_)
                | Element::Roof(_)
                | Element::Shell(_)
                | Element::Morph(_)
                | Element::Component(_)
                | Element::Window(_)
                | Element::Door(_)
                | Element::Stair(_)
                | Element::Railing(_)
                | Element::Ceiling(_)
                | Element::Ramp(_)
                | Element::Footing(_)
                | Element::Toposolid(_)
                | Element::Room(_)
        ) {
            return None;
        }
        let mut j = json!({"id": id, "mark": mark(e), "level": m.level_of(e), "category": m.language.word(category(e)),
            "material": material(m, e)});
        dimensions(m, id, e, &mut j);
        if measure {
            measures(m, id, e, &mut j);
        }
        Some((id, e, j))
    };
    super::rows::each(super::rows::elements(m, among.map(|a| &a.ids)), one).into_iter().flatten().collect()
}
