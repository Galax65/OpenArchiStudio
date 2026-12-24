//! A mixed inventory uses the same units as single-category schedules.
//! A blank cell is not a measured zero. Category-specific properties can
//! be repeated alongside common ones without reevaluating the geometry.
use super::{Faces, From, Kind, Own};
use crate::{
    model::{Element, Id, Model, Schedule},
    view3d::{construction_faces, shell_measures},
};
use serde_json::{Value, json};

pub(crate) const ROLE: &str = "Component Role";
pub(crate) const CORE_MATERIAL: &str = "Body Material";
pub(crate) const GAUGE: &str = "Shell Thickness";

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
            "shell" => "Shell",
            "morph" => "Freeform",
            "void" => "Opening",
            _ => "Object",
        },
    }
}

fn material(m: &Model, e: &Element) -> Value {
    let name = e.params().and_then(|p| p.get(CORE_MATERIAL)).and_then(Value::as_str).unwrap_or_else(|| super::finishes::base(m, e, ""));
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

/// The inventory asks for the area of one reference surface. For a
/// planar sheet the net solid already accounts for holes and operators.
/// For a folded sheet the mitres add material on the outside of a bend:
/// measure the actual generator, including arcs, after parameter edits.
fn shell_area(m: &Model, c: &crate::model::Component, faces: &Faces) -> Option<f64> {
    use crate::object::{Val, worth};
    let obj = m.objects.get(&c.object)?;
    let values = obj.values(&c.type_name, &c.params).ok()?;
    let flexed = obj.flexed(&values).ok()?;
    let [form] = flexed.forms.as_slice() else { return None };
    let depth = (worth(&form.to, &values).ok()? - worth(&form.from, &values).ok()?).abs();
    if depth <= 1e-8 {
        return None;
    }
    let Some(Val::Number(n)) = values.get("Reference Edges") else {
        return Some(faces.values.get("Net Volume")? * 1e3 / depth);
    };
    let lines = form.sketch.get(..*n as usize)?;
    if lines.is_empty() {
        return None;
    }
    let drawn = lines.iter().map(|l| l.curve(&mut |expr| worth(expr, &values))).collect::<Result<Vec<_>, _>>().ok()?;
    if !m.component_has_cuts(c) {
        let length = drawn.iter().map(|line| line.curve.length()).sum::<f64>();
        return Some(length * depth / 1e6);
    }
    // An oblique cut can remove different areas on the two skins. In the
    // sketch plane each remaining reference triangle projects to its edge.
    let frame = flexed.frame(&form.host).ok()?;
    let panels = form.extrusion_panels(&drawn).ok()?;
    let edges: Vec<_> = panels.iter().flat_map(|line| line.curve.segments()).collect();
    let pieces = m.cached_pieces(c, &m.shape_key(c)).ok()?;
    let mut area = 0.;
    for tri in pieces.iter().flat_map(|piece| &piece.tris) {
        let profile = tri.map(|[x, y, z]| frame.local([x, if c.mirrored { -y } else { y }, z]).0);
        if edges.iter().any(|e| profile.iter().all(|&p| crate::geom::dist_to_segment(p, e.start, e.end) <= 1e-4)) {
            use crate::view3d::{cross, dot, sub};
            let [a, b, d] = *tri;
            let normal = cross(sub(b, a), sub(d, a));
            area += dot(normal, normal).sqrt() * 0.5;
        }
    }
    Some(area / 1e6)
}

/// The glass area includes the faces and edges. A variant may exclude
/// its volume, even if the frame and panes share the same finish.
fn glazed_measures(m: &Model, o: &crate::model::Opening, glass: &str) -> Option<(f64, f64)> {
    use crate::object::{Val, worth};
    let def = m.objects.get(o.object.as_ref()?)?;
    let values = def.values_in(&o.type_name, &o.params, m.thickness(m.wall(o.host)?)).ok()?;
    let exclude_glass = matches!(values.get("Measure Glass Volume"), Some(Val::Number(0.)));
    if !exclude_glass {
        // An open surface must not close a volume against another part's
        // origin. Measure the solids independently, even after a cut.
        if def.nested.is_empty() && !def.forms.iter().any(|f| f.allow_surface || f.open_sweep()) {
            return None;
        }
        let (mut area, mut volume) = (0., 0.);
        for part in def.pieces(&values).ok()? {
            let (surface, solid, _) = shell_measures(&part.tris, None);
            area += surface;
            if !part.surface {
                volume += solid;
            }
        }
        return Some((area / 1e6, volume / 1e9));
    }
    if !def.nested.is_empty() || def.adaptive.is_some() {
        return None;
    }
    // Pieces follow the visible solids in source order. A lining can
    // disappear when a change to the host brings it flush with the frame.
    let mut pieces = def.pieces(&values).ok()?.into_iter();
    let (mut area, mut volume) = (0., 0.);
    for form in def.forms.iter().filter(|form| !form.void) {
        if let Some(visible) = &form.visible
            && worth(visible, &values).ok()? == 0.
        {
            continue;
        }
        let part = pieces.next()?;
        let (surface, solid, _) = shell_measures(&part.tris, None);
        area += surface;
        if !part.surface && form.material != glass {
            volume += solid;
        }
    }
    pieces.next().is_none().then_some((area / 1e6, volume / 1e9))
}

fn measures(m: &Model, id: Id, e: &Element, j: &mut Value) {
    match e {
        Element::Window(o) | Element::Door(o)
            if let Some((area, volume)) = glazed_measures(m, o, if matches!(e, Element::Door(_)) { "Glazing" } else { "PanelFinish" }) =>
        {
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
            if let Element::Component(c) = e
                && role(e) == "shell"
            {
                j["area"] = json!(shell_area(m, c, &faces));
            } else {
                j["area"] = faces.value(m, if matches!(e, Element::Component(_)) { "Surface Area" } else { "Top Surface Area" });
            }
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
                && let Ok(values) = object.values_in(&o.type_name, &o.params, m.thickness(wall))
                && let Some(crate::object::Val::Number(reveals)) = values.get("Measure Reveals")
                && let Ok(d) = m.opening_dims(e)
            {
                let area = if *reveals != 0. { 2. * (d.width + d.height) * m.thickness(wall) } else { 0. };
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
            j["length"] = json!(crate::walls::Axis::of(w).length());
            if let Some(t) = m.types.wall.get(&w.type_name) {
                j["thickness"] = json!(t.thickness);
                j["width"] = json!(t.thickness);
            }
            j["inclination"] = json!(90.);
        }
        Element::Floor(f) => j["thickness"] = json!(m.floor_depth(f)),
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
            }
            j["inclination"] = json!(90.);
        }
        Element::Beam(_) => {
            if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                j["width"] = json!(t.width);
                j["height"] = json!(t.depth);
                let length = g.length();
                j["length"] = json!(length);
                if length > 0. && g.half_angle == 0.0 {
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
            "shell" => j["thickness"] = c.params.get(GAUGE).cloned().unwrap_or_default(),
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

pub(super) fn sources<'a>(m: &'a Model, sc: &Schedule) -> Vec<(Id, &'a Element, Value)> {
    let names = sc.fields.iter().map(|f| &f.name).chain(sc.filters.iter().map(|f| &f.field)).chain(sc.sort.iter().map(|s| &s.field));
    let measure = sc.fields.iter().any(|f| f.formula.is_some())
        || names
            .into_iter()
            .any(|n| FIELDS.iter().any(|(name, _, from)| n == name && matches!(from, From::Inventory(_, "area" | "volume"))));
    let mut out = Vec::new();
    for (&id, e) in m.elements.iter() {
        if !matches!(
            e,
            Element::Wall(_)
                | Element::Column(_)
                | Element::StructuralColumn(_)
                | Element::Beam(_)
                | Element::Floor(_)
                | Element::Roof(_)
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
            continue;
        }
        let mut j = json!({"id": id, "mark": mark(e), "level": m.level_of(e), "category": m.language.word(category(e)),
            "material": material(m, e)});
        dimensions(m, id, e, &mut j);
        out.push((id, e, j));
    }
    if measure {
        // Preserve row and reduction order. Only independent geometry
        // queries run concurrently on the bounded modelling workers.
        if out.len() >= 128
            && let Some(pool) = crate::view3d::render_pool()
        {
            use rayon::prelude::*;
            pool.install(|| out.par_iter_mut().for_each(|(id, e, j)| measures(m, *id, e, j)));
        } else {
            for (id, e, j) in &mut out {
                measures(m, *id, e, j);
            }
        }
    }
    out
}
