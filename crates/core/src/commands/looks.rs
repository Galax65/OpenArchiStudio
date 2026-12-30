//! How a view looks: graphics, section boxes, cameras, templates, filters, phases and design options.

use super::*;

pub(super) fn document_3d(s: &mut Session, p: &Value) -> R {
    use crate::model::{ParallelFrame, Perspective, ViewCamera};
    use crate::view3d::{Camera, document::Document, dot};
    let c = "document_3d";
    only(
        c,
        p,
        &[
            "name",
            "view",
            "replace",
            "reference",
            "ids",
            "azimuth",
            "elevation",
            "target",
            "width",
            "height",
            "scale",
            "lens",
            "section_box",
            "sheet",
            "sun",
        ],
    )?;
    let m = &s.model;
    let from = if p.get("view").is_some() { Some(view_param(c, m, p, false)?) } else { m.default_3d() };
    let mut v = match from.map(|id| m.elements.get(id)) {
        Some(Some(Element::View3D(v))) => v.clone(),
        None => View3D::default_view(),
        _ => return Err(bad(c, "expected a 3D view")),
    };
    let previous = if let Some(value) = p.get("replace") {
        let id = view_param(c, m, &json!({"view":value}), false)?;
        match m.elements.get(id) {
            Some(Element::View3D(old)) if old.document.is_some() => Some((id, old)),
            _ => return Err(bad(c, "expected a 3D document")),
        }
    } else {
        None
    };
    let name = name_param(c, p, "name")?.or_else(|| previous.map(|(_, v)| v.name.clone())).ok_or("give the document a name")?;
    if m.view_named(&name).is_some_and(|id| previous.is_none_or(|(key, _)| key != id)) || name == "{3D}" {
        return Err(bad(c, "a view already has this name"));
    }
    let source = previous.and_then(|(_, v)| v.document.as_ref().map(|d| d.source)).unwrap_or_else(Guid::new);
    let old_doc = previous.and_then(|(_, v)| v.document.as_deref());
    let reference = string(c, p, "reference")?.unwrap_or_else(|| old_doc.map(|d| d.reference.clone()).unwrap_or_default());
    let members = if p.get("ids").is_some_and(Value::is_null) {
        None
    } else if p.get("ids").is_some() {
        let ids = ids_param_with_limit(c, m, p, m.elements.len())?;
        if ids.is_empty() {
            return Err(bad(c, "the selection is empty"));
        }
        Some(ids.into_iter().map(|id| m.guid(id)).collect())
    } else {
        v.document.as_ref().and_then(|d| d.members.clone())
    };
    let width = num(c, p, "width")?.unwrap_or(12000.);
    let height = num(c, p, "height")?.unwrap_or(8000.);
    if !(0.001..=MAX_COORD).contains(&width) || !(0.001..=MAX_COORD).contains(&height) {
        return Err(bad(c, "invalid document size"));
    }
    let target = if p.get("target").is_some() {
        point3_req(c, p, "target")?
    } else {
        v.parallel_frame.map(|f| f.target).or_else(|| v.camera.map(|c| c.target)).unwrap_or([0.; 3])
    };
    v.azimuth = num(c, p, "azimuth")?.unwrap_or(v.azimuth);
    v.elevation = num(c, p, "elevation")?.unwrap_or(v.elevation);
    let lens = if p.get("lens").is_some_and(Value::is_null) { None } else { num(c, p, "lens")?.or(v.lens()) };
    let cam = Camera {
        azimuth: v.azimuth,
        elevation: v.elevation,
        target,
        width: 10000,
        height: ((height / width) * 10000.).round() as u32,
        scale: 10000. / width,
        lens,
    };
    let (_, r, u) = cam.axes();
    let center = if let Some(lens) = lens {
        v.camera = Some(ViewCamera { eye: cam.eye().ok_or("invalid lens")?, target });
        v.parallel_frame = None;
        v.perspective = Some(Perspective { lens, on: true });
        P2(0., 0.)
    } else {
        v.camera = None;
        v.perspective = None;
        v.parallel_frame = Some(ParallelFrame { target, height });
        P2(dot(r, target), dot(u, target))
    };
    if let Some(b) = p.get("section_box") {
        v.section_box = serde_json::from_value(b.clone()).map_err(|e| bad(c, e.to_string()))?;
        v.scope_box = None;
    }
    let half = P2(width, height) * 0.5;
    let bounds = [center - half, center + half];
    let (axes, bounds, center) = if from.is_some()
        && previous.map(|(id, _)| id) == from
        && ["azimuth", "elevation", "target", "lens", "width", "height"].iter().all(|key| p.get(key).is_none())
        && let Some(old) = old_doc
    {
        let [a, b] = old.bounds;
        (old.axes, old.bounds, (a + b) * 0.5)
    } else {
        (None, bounds, center)
    };
    if from.is_some()
        && previous.map(|(id, _)| id) == from
        && ["azimuth", "elevation", "target", "lens", "width", "height"].iter().all(|key| p.get(key).is_none())
        && let Some((_, prior)) = previous
    {
        v.parallel_frame = prior.parallel_frame;
        v.camera = prior.camera;
        v.perspective = prior.perspective;
    }
    let sun = previous.map_or(v.graphics.sun, |(_, old)| old.graphics.sun);
    v.graphics.sun = edited_sun(c, p, sun)?;
    v.document =
        Some(Box::new(Document { source, reference, members, axes, bounds, paper_offsets: Default::default(), lighting: Vec::new() }));
    v.name = name;
    let scale = num(c, p, "scale")?;
    let id = if let Some((id, _)) = previous {
        // Sibling views share geometry, while names, view graphics, dimensions
        // and placement IDs belong to the respective view.
        let siblings: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&key, e)| match e {
                Element::View3D(old) if old.document.as_ref().is_some_and(|d| d.source == source) => Some(key),
                _ => None,
            })
            .collect();
        let m = s.model_mut();
        let mut shift = std::collections::BTreeMap::new();
        for key in siblings {
            let guid = m.guid(key);
            if let Some(Element::View3D(old)) = m.elements.get_mut(key) {
                if let Some(doc) = &old.document {
                    let [a, b] = doc.bounds;
                    shift.insert(guid, center - (a + b) * 0.5);
                }
                let previous_offsets = old.document.take().map(|d| d.paper_offsets).unwrap_or_default();
                old.document = v.document.clone();
                if let Some(doc) = &mut old.document {
                    doc.paper_offsets = previous_offsets;
                }
                old.azimuth = v.azimuth;
                old.elevation = v.elevation;
                old.camera = v.camera;
                old.parallel_frame = v.parallel_frame;
                old.perspective = v.perspective;
                old.section_box = v.section_box;
                old.scope_box = v.scope_box;
                if key == id {
                    old.graphics.sun = v.graphics.sun;
                    old.name = v.name.clone();
                    if let Some(sc) = scale {
                        old.graphics.scale = Some(sc);
                    }
                }
            }
        }
        let frames: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&key, e)| match e {
                Element::Viewport(vp) if vp.crop.is_some() && shift.contains_key(&vp.view) => Some(key),
                _ => None,
            })
            .collect();
        for key in frames {
            if let Some(Element::Viewport(vp)) = m.elements.get_mut(key) {
                vp.crop = vp.crop.map(|r| r.map(|p| p + shift[&vp.view]));
            }
        }
        id
    } else {
        v.graphics.scale = scale.or(v.graphics.scale).or(Some(100.));
        let pen = from.map(|id| m.pen_set(id)).unwrap_or(m.pen_sets.model);
        let m = s.model_mut();
        let id = m.insert(Element::View3D(v));
        if let Some(parent) = from {
            m.copy_graphic_assignments(m.guid(parent), id);
        }
        if pen != 0 {
            let guid = m.guid(id);
            m.pen_sets.assigned.insert(guid, pen);
        }
        id
    };
    let mut result = json!({"id":id,"source":source,"bounds":bounds,"sun":graphics::graphics_of(&s.model,id).map(|g|g.sun)});
    if let Some(sheet) = p.get("sheet") {
        result["placement"] = place(s, &json!({"view":id,"sheet":sheet}))?;
    }
    Ok(result)
}

pub(super) fn selection_groups(s: &mut Session, p: &Value) -> R {
    let c = "selection_groups";
    only(c, p, &["ids", "action"])?;
    let ids: Vec<Id> = serde_json::from_value(p.get("ids").cloned().unwrap_or_else(|| json!([]))).map_err(|e| bad(c, e))?;
    if ids.iter().any(|&id| s.model.elements.get(id).is_none()) {
        return Err(bad(c, "unknown group member"));
    }
    let expanded = s.model.selection_members(&ids);
    match p.get("action").and_then(Value::as_str).unwrap_or("members") {
        "group" => {
            let key = s.model_mut().group_elements(&ids).map_err(|e| bad(c, e))?;
            Ok(json!({"group":key,"ids":expanded}))
        }
        "ungroup" => {
            s.model_mut().dissolve_groups(&ids).map_err(|e| bad(c, e))?;
            Ok(json!({"ids":expanded}))
        }
        "members" => {
            let groups = &s.model.project_layers.groups;
            if ids.is_empty() {
                return Ok(json!({"groups":groups.members(),"source_only":groups.unresolved()}));
            }
            let roots = ids.iter().map(|&id| s.model.selection_group(id)).collect::<Vec<_>>();
            Ok(json!({"groups":roots,"ids":expanded}))
        }
        _ => Err(bad(c, "expected group, ungroup or members")),
    }
}

// Assign the first setting directly to the working 3D window. A read
// without an assignment must not create a view or consume an id.
fn assignment_target(s: &mut Session, v: &Value, p: &Value) -> Option<Id> {
    if v.as_str() == Some("{3D}") {
        s.model.default_3d().or_else(|| p.get("set").map(|_| s.model_mut().insert(Element::View3D(View3D::default_view()))))
    } else {
        v.as_u64()
    }
}

pub(super) fn renovation_filters(s: &mut Session, p: &Value) -> R {
    let c = "renovation_filters";
    only(c, p, &["catalogue", "renamed", "target", "set", "ids"])?;
    if let Some(data) = p.get("ids") {
        only(c, p, &["ids", "set"])?;
        let ids: Vec<Id> = serde_json::from_value(data.clone()).map_err(|e| bad(c, e))?;
        if ids.is_empty()
            || ids.iter().any(|&id| s.model.elements.get(id).is_none_or(|e| !graphics::drawn(graphics::category_of(&s.model, e))))
        {
            return Err(bad(c, "expected drawable elements"));
        }
        if let Some(v) = p.get("set") {
            let name: Option<String> = serde_json::from_value(v.clone()).map_err(|e| bad(c, e))?;
            if name.as_ref().is_some_and(|n| !s.model.phase_filters.contains_key(n)) {
                return Err(bad(c, "unknown renovation filter"));
            }
            let m = s.model_mut();
            for &id in &ids {
                let key = m.guid(id);
                let map = &mut m.project_layers.overrides.element_filters;
                if let Some(n) = &name {
                    map.insert(key, n.clone());
                } else {
                    map.remove(&key);
                }
            }
        }
        return Ok(
            json!({"ids":ids,"filters":ids.iter().map(|&id|s.model.project_layers.overrides.element_filters.get(&s.model.guid(id))).collect::<Vec<_>>()}),
        );
    }
    let target = p
        .get("target")
        .map(|v| {
            assignment_target(s, v, p)
                .filter(|&id| {
                    graphics::graphics_of(&s.model, id).is_some() || matches!(s.model.elements.get(id), Some(Element::Viewport(_)))
                })
                .map(|id| s.model.guid(id))
                .ok_or_else(|| bad(c, "expected view or drawing"))
        })
        .transpose()?;
    if p.get("catalogue").is_some() || p.get("renamed").is_some() || p.get("set").is_some() {
        let filters = p.get("catalogue").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|e| bad(c, e))?;
        let renamed = p.get("renamed").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|e| bad(c, e))?.unwrap_or_default();
        let assignment = if let Some(value) = p.get("set") {
            let name = serde_json::from_value(value.clone()).map_err(|e| bad(c, e))?;
            Some((target.ok_or_else(|| bad(c, "missing view or drawing"))?, name))
        } else {
            None
        };
        s.model_mut().set_renovation(filters, renamed, assignment).map_err(|e| bad(c, e))?;
    }
    let m = &s.model;
    if let Some(id) = target {
        let name = m.renovation_name(id);
        let own = if matches!(m.elements.get(id), Some(Element::Viewport(_))) {
            m.project_layers.overrides.drawing_filters.get(&id).map(String::as_str)
        } else {
            name
        };
        Ok(json!({"set":own,"effective":name}))
    } else {
        Ok(
            json!({"catalogue":m.phase_filters,"drawings":m.project_layers.overrides.drawing_filters,"elements":m.project_layers.overrides.element_filters}),
        )
    }
}

pub(super) fn graphic_overrides(s: &mut Session, p: &Value) -> R {
    let c = "graphic_overrides";
    only(c, p, &["catalogue", "target", "set"])?;
    let target = p
        .get("target")
        .map(|v| {
            assignment_target(s, v, p)
                .filter(|&id| {
                    graphics::graphics_of(&s.model, id).is_some() || matches!(s.model.elements.get(id), Some(Element::Viewport(_)))
                })
                .map(|id| s.model.guid(id))
                .ok_or_else(|| bad(c, "expected a view or placed view"))
        })
        .transpose()?;
    let mut book = s.model.project_layers.overrides.clone();
    if let Some(data) = p.get("catalogue") {
        book.catalogue = serde_json::from_value(data.clone()).map_err(|e| bad(c, e))?;
    }
    if let Some(v) = p.get("set") {
        let key = target.ok_or_else(|| bad(c, "an assignment needs a target"))?;
        if v.is_null() {
            book.assigned.remove(&key);
        } else {
            let set = v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(c, "invalid combination"))?;
            book.assigned.insert(key, set);
        }
    }
    book.validate().map_err(|e| bad(c, e))?;
    if p.get("catalogue").is_some() {
        for r in book.catalogue.rules.values() {
            if let Some(filter) = &r.properties {
                filter.check(&s.model).map_err(|e| bad(c, e))?;
            }
        }
    }
    if book != s.model.project_layers.overrides {
        s.model_mut().project_layers.overrides = book;
    }
    let book = &s.model.project_layers.overrides;
    if let Some(key) = target {
        Ok(json!({"set":book.assigned.get(&key),"effective":s.model.graphic_combination(key)}))
    } else {
        Ok(json!(book))
    }
}

pub(super) fn model_options(s: &mut Session, p: &Value) -> R {
    let c = "model_options";
    only(c, p, &["catalogue"])?;
    if let Some(value) = p.get("catalogue") {
        let book: crate::model_options::Book = serde_json::from_value(value.clone()).map_err(|e| bad(c, e))?;
        book.validate().map_err(|e| bad(c, e))?;
        if book != s.model.model_options {
            for (_, e) in s.model.elements.iter() {
                if let Some(g) = graphics::graphics_of_element(e) {
                    book.check_id(g.model_options_id).map_err(|_| bad(c, "a view still uses this combination"))?;
                }
            }
            let model = s.model_mut();
            model.model_options = book;
            model.derived = Default::default();
        }
    }
    Ok(json!(s.model.model_options))
}

pub(super) fn pen_sets(s: &mut Session, p: &Value) -> R {
    let c = "pen_sets";
    only(c, p, &["catalogue", "view", "drawing", "layout", "set", "ids", "number", "save_as", "rename", "remove", "entry"])?;
    let value = |k: &str| p[k].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(c, format!("invalid {k}")));
    let view = p
        .get("view")
        .map(|v| {
            assignment_target(s, v, p)
                .filter(|i| s.model.sheet(*i).is_some() || graphics::graphics_of(&s.model, *i).is_some())
                .ok_or_else(|| bad(c, "expected a view or layout"))
        })
        .transpose()?;
    let drawing = p
        .get("drawing")
        .map(|v| {
            v.as_u64()
                .filter(|i| matches!(s.model.elements.get(*i), Some(Element::Viewport(_) | Element::Image(_))))
                .ok_or_else(|| bad(c, "expected a placed drawing"))
        })
        .transpose()?;
    let layout = flag(c, p, "layout")?;
    if view.is_some() as u8 + drawing.is_some() as u8 + layout as u8 > 1 {
        return Err(bad(c, "choose one target"));
    }
    let target = view.or(drawing);
    let mut book = s.model.pen_sets.clone();
    if let Some(data) = p.get("catalogue") {
        book.sets = serde_json::from_value(data.clone()).map_err(|e| bad(c, e.to_string()))?;
    }
    let current = target.map_or(if layout { book.layout } else { book.model }, |id| s.model.pen_set(id));
    let mut key = if p.get("set").is_some() { value("set")? } else { current };
    if key != 0 && !book.sets.contains_key(&key) {
        return Err(bad(c, "unknown pen set"));
    }
    let number =
        p.get("number").map(|_| value("number").and_then(|n| u8::try_from(n).map_err(|_| bad(c, "invalid pen number")))).transpose()?;
    if let Some(name) = name_param(c, p, "save_as")? {
        let mut set = book.sets.get(&key).map(|s| (**s).clone()).unwrap_or_else(|| crate::pen_sets::Set::new(name.clone()));
        set.name = name;
        key = book.sets.keys().next_back().copied().unwrap_or(0).checked_add(1).ok_or("pen set id overflow")?;
        book.sets.insert(key, std::sync::Arc::new(set));
    }
    if let Some(name) = name_param(c, p, "rename")? {
        std::sync::Arc::make_mut(book.sets.get_mut(&key).ok_or("choose a named set")?).name = name;
    }
    if let Some(v) = p.get("entry") {
        let n = number.and_then(|n| n.checked_sub(1)).ok_or("choose a pen from 1 to 255")?;
        let set = std::sync::Arc::make_mut(book.sets.get_mut(&key).ok_or("choose a named set")?);
        let pen = set.pens.get_mut(usize::from(n)).ok_or("missing pen")?;
        let mut original = json!(pen);
        merge(&mut original, v);
        *pen = serde_json::from_value(original).map_err(|e| bad(c, e.to_string()))?;
    }
    if p.get("ids").is_some() {
        let n = number.ok_or("choose a pen number")?;
        for id in ids_param(c, &s.model, p)? {
            let guid = s.model.guid(id);
            if n == 0 {
                book.numbers.remove(&guid);
            } else {
                book.numbers.insert(guid, n);
            }
        }
    }
    if flag(c, p, "remove")? {
        if book.in_use(key) || book.sets.remove(&key).is_none() {
            return Err(bad(c, "pen set is missing or in use"));
        }
    } else if p.get("save_as").is_some()
        || (p.get("set").is_some() && (layout || target.is_some() || (p.get("entry").is_none() && p.get("rename").is_none())))
    {
        if layout || view.is_some_and(|v| s.model.sheet(v).is_some()) {
            book.layout = key;
        } else if let Some(id) = target {
            let guid = s.model.guid(id);
            if key == 0 {
                book.assigned.remove(&guid);
            } else {
                book.assigned.insert(guid, key);
            }
        } else {
            book.model = key;
        }
    }
    book.validate().map_err(|e| bad(c, e))?;
    if s.model.pen_sets != book {
        s.model_mut().pen_sets = book;
    }
    let m = &s.model;
    let active = target.map_or(if layout { m.pen_sets.layout } else { m.pen_sets.model }, |id| m.pen_set(id));
    let mut result =
        json!({"set":active,"sets":m.pen_sets.ordered().into_iter().map(|(id,v)|json!({"id":id,"name":v.name})).collect::<Vec<_>>()});
    if let Some(set) = m.pen_sets.sets.get(&active) {
        if let Some(n) = number {
            result["entry"] = json!(set.entry(n));
        } else if p.get("set").is_none() {
            result["pens"] = json!(set.pens);
        }
    }
    Ok(result)
}

pub(super) fn project_layers(s: &mut Session, p: &Value) -> R {
    let c = "layers";
    only(c, p, &["catalogue", "view", "combination", "layer", "ids", "display_order", "symbol"])?;
    if let Some(v) = p.get("catalogue") {
        let cat = serde_json::from_value(v.clone()).map_err(|e| bad(c, e))?;
        let model = s.model_mut();
        model.project_layers.catalogue = cat;
        // Intersection groups change the geometry of dependent operators,
        // even when the elements themselves have not been modified.
        model.derived = Default::default();
    }
    let view = match p.get("view") {
        Some(Value::String(n)) if n == "{3D}" => {
            s.model.default_3d().or_else(|| p.get("combination").map(|_| s.model_mut().insert(Element::View3D(View3D::default_view()))))
        }
        Some(n) => Some(n.as_u64().ok_or_else(|| bad(c, "expected a view or layout id"))?),
        None => None,
    };
    let number = |key: &str| p[key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(c, format!("expected numeric {key}")));
    if p.get("combination").is_some() {
        let id = view.ok_or_else(|| bad(c, "choose a view or layout"))?;
        let key = number("combination")?;
        if !s.model.project_layers.catalogue.combinations.contains_key(&key) {
            return Err(bad(c, "unknown combination"));
        }
        if s.model.sheet(id).is_some() {
            s.model_mut().project_layers.layout = key;
        } else if let Some(Element::Schedule(sc)) = s.model_mut().elements.get_mut(id) {
            sc.layer_combination = (key != 0).then_some(key);
        } else {
            let source = s.model.plan_source(id);
            let mut g = graphics::graphics_of(&s.model, source).cloned().ok_or_else(|| bad(c, "not a graphical view"))?;
            g.layer_combination = key;
            set_graphics(s.model_mut(), source, g);
        }
    }
    if p.get("combination").is_some() {
        s.model_mut().drop_custom_combinations();
    }
    if p.get("layer").is_some() {
        let layer = number("layer")?;
        if !s.model.project_layers.catalogue.layers.contains_key(&layer) {
            return Err(bad(c, "unknown layer"));
        }
        let state = view.and_then(|v| s.model.layer_state(v));
        let mut add = Vec::new();
        for id in ids_param(c, &s.model, p)? {
            let id = s.model.layer_owner(id);
            if !s.model.elements.get(id).is_some_and(crate::project_layers::assignable) {
                return Err(bad(c, "element cannot be assigned a layer"));
            }
            if state.is_some_and(|v| v.locked.contains(&layer) || v.locked.contains(&s.model.project_layer(id))) {
                return Err(bad(c, "layer locked"));
            }
            add.push((s.model.guid(id), layer));
        }
        let model = s.model_mut();
        model.project_layers.members.extend(add);
        model.derived = Default::default();
    }
    if let Some(v) = p.get("symbol") {
        for id in ids_param(c, &s.model, p)? {
            let e = s.model.elements.get(id).ok_or_else(|| bad(c, "missing element"))?;
            let morph = matches!(e, Element::Morph(_));
            let object = morph || matches!(e, Element::Component(_) | Element::Door(_) | Element::Window(_));
            let shell = matches!(e, Element::Shell(_));
            let wall = matches!(e, Element::Wall(_));
            let home = s.model.plan_home(id, view);
            if v.get("absolute_limit").is_some() && !e.has_projection_limit() {
                return Err(bad(c, "absolute_limit applies to a wall, column, beam, roof, shell or morph"));
            }
            if !object
                && !v.is_null()
                && (home.is_none()
                    || v.as_object().is_none_or(|f| {
                        f.is_empty()
                            || f.keys().any(|k| {
                                k != "stories" && k != "absolute_limit" && !(shell && k == "display") && !(wall && k == "fill_pen")
                            })
                    }))
            {
                return Err(bad(c, "set stories on an element with a home story, display on a shell, or fill_pen on a wall"));
            }
            if let Some(display) = v.get("display").and_then(Value::as_str)
                && let Some(why) = match display {
                    "projected" => None,
                    "outlines" if shell || morph => None,
                    "cut" if morph => None,
                    _ if shell => Some("a shell displays `projected` or by its `outlines`"),
                    "outlines" => Some("only a shell or a morph displays by its `outlines`"),
                    "cut" => Some("only a morph displays what is `cut` of it alone"),
                    "symbolic" if morph => {
                        Some("a morph has no symbol: it displays `projected`, `projected_overhead`, `cut`, `outlines` or `overhead`")
                    }
                    _ => None,
                }
            {
                return Err(bad(c, why));
            }
            let global = s.model.level_of(e).is_none() && !matches!(e, Element::Dimension3D(_));
            if view.and_then(|k| s.model.layer_state(k)).is_some_and(|x| x.locked.contains(&s.model.project_layer(id))) {
                return Err(bad(c, "layer locked"));
            }
            let guid = s.model.guid(id);
            if v.is_null() {
                s.model_mut().project_layers.symbols.remove(&guid);
                continue;
            }
            let mut merged = serde_json::to_value(s.model.plan_symbol(id).cloned().unwrap_or_default()).map_err(|e| bad(c, e))?;
            for (k, v) in v.as_object().ok_or_else(|| bad(c, "expected plan symbol settings"))? {
                merged[k] = v.clone();
            }
            let mut symbol: crate::project_layers::PlanSymbol = serde_json::from_value(merged).map_err(|e| bad(c, e))?;
            symbol.marker_level = if global && symbol.stories != crate::project_layers::Stories::Relevant { home } else { None };
            s.model_mut().project_layers.symbols.insert(guid, symbol);
        }
    }
    if let Some(v) = p.get("display_order") {
        let ids = ids_param(c, &s.model, p)?;
        if ids.is_empty() {
            return Err(bad(c, "select at least one element"));
        }
        let active = view.or(s.layer_context.0);
        for &id in &ids {
            if !s.model.elements.get(id).is_some_and(crate::project_layers::assignable) {
                return Err(bad(c, "choose a drawable element"));
            }
            if active.and_then(|k| s.model.layer_state(k)).is_some_and(|x| x.locked.contains(&s.model.project_layer(id))) {
                return Err(bad(c, "layer locked"));
            }
        }
        if v.is_string() {
            let action = serde_json::from_value(v.clone()).map_err(|e| bad(c, e))?;
            s.model_mut().stack_move(&ids, active, action);
        } else {
            let rank = if v.is_null() {
                None
            } else {
                Some(
                    number("display_order")
                        .ok()
                        .filter(|n| (1..=14).contains(n))
                        .ok_or_else(|| bad(c, "display_order must be between 1 and 14"))? as u8,
                )
            };
            for id in ids {
                let guid = s.model.guid(id);
                if let Some(key) = rank {
                    s.model_mut().project_layers.display_order.insert(guid, key);
                } else {
                    s.model_mut().project_layers.display_order.remove(&guid);
                }
            }
        }
    }
    let m = &s.model;
    m.project_layers.validate(m).map_err(|e| bad(c, e))?;
    let ids = if p.get("ids").is_some() { ids_param(c, m, p)? } else { Vec::new() };
    let symbols: BTreeMap<_, _> = ids.iter().map(|&id| (id, m.plan_symbol(id))).collect();
    let order: BTreeMap<_, _> = ids.iter().map(|&id| (id, m.project_layers.display_order.get(&m.guid(id)))).collect();
    let assigned: BTreeMap<_, _> = ids.into_iter().map(|id| (id, m.project_layer(id))).collect();
    Ok(
        json!({"catalogue":m.project_layers.catalogue,"combination":view.map(|id|m.layer_combination(id)),"layers":assigned,"display_order":order,"effective_order":order.keys().map(|&id|(id,m.display_level(id))).collect::<BTreeMap<_,_>>(),"symbols":symbols}),
    )
}

pub(super) fn view_graphics(s: &mut Session, p: &Value) -> R {
    let c = "graphics";
    let is_3d = matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when something first changes in it; asking after it, or changing nothing, makes none.
    let mut view = if is_3d { s.model.default_3d() } else { Some(view_param(c, &s.model, p, false)?) };
    let m = &s.model;
    let was = match view {
        Some(v) => graphics::graphics_of(m, v)
            .cloned()
            .ok_or_else(|| bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view", view_title(m, v))))?,
        None => Graphics::default(),
    };
    let mut g = was.clone();
    edit_graphics(c, m, p, &mut g, false)?;
    if g.stories_3d.is_some() && view.is_some_and(|v| !matches!(m.elements.get(v), Some(Element::View3D(_)))) {
        return Err(bad(c, "stories_3d applies to 3D views only"));
    }
    if g.rotation != 0. && view.is_none_or(|v| m.plan_level(v).is_none()) {
        return Err(bad(c, "rotation applies to plans"));
    }
    if (g.zoom.is_some() || g.zoom_fit || g.zoom_ignore) && view.is_none_or(|v| matches!(m.elements.get(v), Some(Element::View3D(_)))) {
        return Err(bad(c, "zoom and rotation apply to 2D views"));
    }
    if g != was
        && let Some(v) = view
    {
        not_dependent(c, m, v, "graphics")?;
    }
    if g != was {
        // ponytail: checked here too so a refusal names the command, and `Model::check` the rest.
        g.check(&s.model).map_err(|e| bad(c, e))?;
        let v = match view {
            Some(v) => v,
            None => s.model_mut().insert(Element::View3D(View3D::default_view())),
        };
        set_graphics(s.model_mut(), v, g.clone());
        view = Some(v);
    }
    let m = &s.model;
    let in_force = g.resolved(m);
    let mut reply = graphics_reply(&in_force);
    let controlled: Vec<Group> =
        g.template.as_ref().and_then(|n| m.view_templates.get(n)).map(|t| t.controls.iter().copied().collect()).unwrap_or_default();
    reply["view"] = json!(view);
    reply["name"] = json!(view.and_then(|v| m.view_name(v)).unwrap_or("{3D}"));
    // Elements by their ids, as the command takes them.
    reply["hidden_elements"] = json!(g.elements.iter().filter(|(_, o)| o.hidden).filter_map(|(g, _)| m.elements.id(g)).collect::<Vec<_>>());
    reply["elements"] = json!(g.elements.iter().filter_map(|(g, o)| Some((m.elements.id(g)?.to_string(), o))).collect::<BTreeMap<_, _>>());
    reply["template"] = json!(g.template);
    reply["controlled"] = json!(controlled);
    Ok(reply)
}

/// ` (there are: a, b)`, or nothing when there are none.
pub(super) fn known_names(names: &[&str]) -> String {
    if names.is_empty() { String::new() } else { format!(" (there are: {})", names.join(", ")) }
}

pub(super) fn section_box(s: &mut Session, p: &Value) -> R {
    let c = "section_box";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when its box is first set, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a section box", view_title(m, v))));
        }
        Some(v)
    };
    let was = view.and_then(|v| match m.elements.get(v) {
        Some(Element::View3D(v3)) => v3.section_box,
        _ => None,
    });
    let corner = |key: &str| -> Result<Option<[f64; 3]>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(v) => serde_json::from_value::<[f64; 3]>(v.clone())
                .map(Some)
                .map_err(|_| bad(c, format!("`{key}`, a corner of the section box, is [x, y, z] in mm, not {v}"))),
            None => Ok(None),
        }
    };
    let (min, max) = (corner("min")?, corner("max")?);
    let on = match p.get("on") {
        v if absent(v) => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`on` must be true or false, got {v}"))),
        None => true,
    };
    let (min, max) = match (was, min, max) {
        (_, Some(lo), Some(hi)) => (lo, hi),
        (Some(b), lo, hi) => (lo.unwrap_or(b.min), hi.unwrap_or(b.max)),
        (None, lo, hi) => {
            let (flo, fhi) = m
                .model_box()
                .ok_or_else(|| bad(c, "there's nothing in the project to fit a section box round: give its `min` and `max`"))?;
            let fitted = SectionBox::around((flo, fhi));
            (lo.unwrap_or(fitted.min), hi.unwrap_or(fitted.max))
        }
    };
    let b = SectionBox { min, max, on };
    let v = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.section_box = Some(b);
    }
    Ok(json!({"view": v, "on": b.on, "min": b.min, "max": b.max}))
}

pub(super) fn orient_to_view(s: &mut Session, p: &Value) -> R {
    let c = "orient_to_view";
    only(c, p, &["view", "to", "ceiling", "box"])?;
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view is oriented to another", view_title(m, v))));
        }
        Some(v)
    };
    let to = match p.get("to") {
        v if absent(v) => {
            return Err(bad(c, "`to` is the view to orient to: a plan's, a section's, an elevation's or a 3D view's name or id"));
        }
        Some(v) => view_param(c, m, &json!({"view": v}), false)?,
        None => return Err(bad(c, "`to` is the view to orient to")),
    };
    let flag = |key: &str| match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(None),
    };
    let (ceiling, cut) = (flag("ceiling")?.unwrap_or(false), flag("box")?.unwrap_or(true));
    let Some(o) = crate::orient::orient(m, to, ceiling) else {
        return Err(bad(c, format!("{} can't be oriented to: only a plan, a section, an elevation or a 3D view", view_title(m, to))));
    };
    let boxed = o.section_box.filter(|_| cut);
    let mut out = json!({"view": view, "to": to, "azimuth": o.azimuth, "elevation": o.elevation, "section_box": null});
    if let Some((min, max)) = boxed {
        let v = match view {
            Some(v) => v,
            None => s.model_mut().insert(Element::View3D(View3D::default_view())),
        };
        if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
            v3.section_box = Some(SectionBox { min, max, on: true });
        }
        (out["view"], out["section_box"]) = (json!(v), json!({"min": min, "max": max}));
    }
    Ok(out)
}

pub(super) fn perspective(s: &mut Session, p: &Value) -> R {
    let c = "perspective";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when it's first turned, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view is seen in perspective", view_title(m, v))));
        }
        Some(v)
    };
    let was = view.and_then(|v| match m.elements.get(v) {
        Some(Element::View3D(v3)) => v3.perspective,
        _ => None,
    });
    let on = match p.get("on") {
        v if absent(v) => true,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`on` must be true or false, got {v}"))),
        None => true,
    };
    let lens = num(c, p, "lens")?.or(was.map(|w| w.lens)).unwrap_or(view3d::LENS);
    let v = match view {
        Some(v) => v,
        // The implicit {3D} view is already visible. Materializing it to
        // change its projection must not alter category visibility or fit.
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    let set = Perspective { lens, on };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.perspective = Some(set);
    }
    Ok(json!({"view": v, "on": on, "lens": lens}))
}

pub(super) fn graphic_display_options(s: &mut Session, p: &Value) -> R {
    let c = "graphic_display_options";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // The default 3D view is made when its options first change, as when its graphics first change.
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has graphic display options", view_title(m, v))));
        }
        Some(v)
    };
    let was = view
        .and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.display),
            _ => None,
        })
        .unwrap_or_default();
    let on = |key: &str| match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
        None => Ok(None),
    };
    let most = view3d::MAX_SILHOUETTE;
    let silhouette = match p.get("silhouette") {
        v if absent(v) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|px| px.fract() == 0.0 && (0.0..=f64::from(most)).contains(px))
                .map(|px| px as u32)
                .ok_or_else(|| bad(c, format!("`silhouette` is how many px wide the outline is, a whole number 0 to {most}, got {v}")))?,
        ),
        None => None,
    };
    let now = view3d::DisplayOptions {
        edges: on("edges")?.unwrap_or(was.edges),
        silhouette: silhouette.unwrap_or(was.silhouette),
        ambient_shadows: on("ambient_shadows")?.unwrap_or(was.ambient_shadows),
        eye_dome: on("eye_dome")?.unwrap_or(was.eye_dome),
    };
    let mut graphics = view.and_then(|id| graphics::graphics_of(m, id)).cloned().unwrap_or_default();
    let before = graphics.sun;
    if let Some(sun) = p.get("sun") {
        edit_graphics(c, m, &json!({"sun":sun}), &mut graphics, false)?;
        graphics.check(m).map_err(|why| bad(c, why))?;
    }
    // Daylight is shared by all cameras. Changing only the light sources
    // does not need to create a default view or modify any camera.
    let daylight = match p.get("daylight") {
        None => m.daylight,
        Some(Value::Null) => None,
        Some(patch @ Value::Object(_)) => {
            only(c, patch, &["sun_color", "ambient_color", "sun_intensity", "ambient_intensity", "sun_to_ambient"])?;
            let mut now = json!(m.daylight.unwrap_or_default());
            merge(&mut now, patch);
            let light: graphics::Daylight = serde_json::from_value(now).map_err(|e| bad(c, format!("daylight: {e}")))?;
            light.check().map_err(|why| bad(c, why))?;
            Some(light)
        }
        Some(_) => return Err(bad(c, "daylight must be an object or null")),
    };
    if daylight != m.daylight {
        s.model_mut().daylight = daylight;
    }
    let changed = now != was || before != graphics.sun;
    let view = match view {
        None if changed => Some(s.model_mut().insert(Element::View3D(View3D::default_view()))),
        v => v,
    };
    if let (true, Some(v)) = (changed, view)
        && let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v)
    {
        v3.graphics.sun = graphics.sun;
        v3.display = now;
    }
    let mut reply = json!({
        "view": view, "edges": now.edges, "silhouette": now.silhouette, "ambient_shadows": now.ambient_shadows,
        "eye_dome": now.eye_dome, "sun":graphics.sun,
    });
    if let Some(light) = daylight {
        reply["daylight"] = json!(light);
    }
    Ok(reply)
}

pub(super) fn background(s: &mut Session, p: &Value) -> R {
    use view3d::background::{Background, Fill, Fit, GROUND, HAZE, KINDS, MAX_STOPS, SKY, Stop};
    let c = "background";
    only(c, p, &["view", "kind", "color", "top", "bottom", "stops", "path", "picture", "fit", "ground"])?;
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a background", view_title(m, v))));
        }
        Some(v)
    };
    let was = view
        .and_then(|v| match m.elements.get(v) {
            Some(Element::View3D(v3)) => Some(v3.background.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let col = |key: &str, v: &Value| colour(v).ok_or_else(|| bad(c, format!("`{key}` is a colour, \"#rrggbb\" or [r, g, b], not {v}")));
    // The ground under the horizon: a colour, or false (or null) for none; left out, as it was.
    let ground = match p.get("ground") {
        None => was.ground,
        Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(was.ground.unwrap_or(GROUND)),
        Some(v) => Some(col("ground", v)?),
    };
    let kind = string(c, p, "kind")?;
    if kind.is_none()
        && let Some(k) = ["color", "top", "bottom", "stops", "path", "picture", "fit"].iter().find(|k| !absent(p.get(**k)))
    {
        return Err(bad(c, format!("`{k}` goes with a `kind`: one of {}", KINDS.join(", "))));
    }
    // What it had of each colour, else a sky's and a ground's.
    let (top0, bottom0) = match &was.fill {
        Fill::Solid { color } => (*color, *color),
        Fill::TwoColor { top, bottom } => (*top, *bottom),
        _ => (SKY, GROUND),
    };
    let given = |key: &str, or: [u8; 3]| -> Result<[u8; 3], String> {
        match p.get(key) {
            v if absent(v) => Ok(or),
            Some(v) => col(key, v),
            None => Ok(or),
        }
    };
    let unused = |kind: &str, keys: &[&str]| -> Result<(), String> {
        match keys.iter().find(|k| !absent(p.get(**k))) {
            Some(k) => Err(bad(c, format!("`{k}` isn't a {kind} background's"))),
            None => Ok(()),
        }
    };
    let mut picture = None;
    let fill = match kind.as_deref() {
        None => was.fill.clone(),
        Some("none") => {
            unused("none", &["color", "top", "bottom", "stops", "path", "picture", "fit"])?;
            Fill::None
        }
        Some("solid") => {
            unused("solid", &["top", "bottom", "stops", "path", "picture", "fit"])?;
            Fill::Solid { color: given("color", top0)? }
        }
        Some("two_color") => {
            unused("two_color", &["color", "stops", "path", "picture", "fit"])?;
            Fill::TwoColor { top: given("top", top0)?, bottom: given("bottom", bottom0)? }
        }
        Some("gradient") => {
            unused("gradient", &["color", "top", "bottom", "path", "picture", "fit"])?;
            let stops = match p.get("stops") {
                v if absent(v) => match &was.fill {
                    Fill::Gradient { stops } => stops.clone(),
                    _ => vec![Stop { at: 0.0, color: SKY }, Stop { at: 50.0, color: HAZE }, Stop { at: 100.0, color: GROUND }],
                },
                Some(Value::Array(a)) if !a.is_empty() && a.len() <= MAX_STOPS => {
                    a.iter()
                        .map(|v| {
                            let (at, colour_v) = match v {
                                Value::Array(pair) if pair.len() == 2 => (&pair[0], &pair[1]),
                                Value::Object(o) if o.len() == 2 => {
                                    (o.get("at").unwrap_or(&Value::Null), o.get("color").unwrap_or(&Value::Null))
                                }
                                _ => return Err(bad(c, format!("a stop is [percent, colour] or {{at, color}}, not {v}"))),
                            };
                            let at = at.as_f64().filter(|x| (0.0..=100.0).contains(x)).ok_or_else(|| {
                                bad(c, format!("a stop's place is a percent from 0 (the top) to 100 (the bottom), not {at}"))
                            })?;
                            Ok(Stop { at, color: col("stops", colour_v)? })
                        })
                        .collect::<Result<Vec<_>, _>>()?
                }
                Some(v) => return Err(bad(c, format!("`stops` is a list of 1 to {MAX_STOPS} [percent, colour], not {v}"))),
                None => Vec::new(),
            };
            Fill::Gradient { stops }
        }
        Some("image") => {
            unused("image", &["color", "top", "bottom", "stops"])?;
            let fit = match string(c, p, "fit")? {
                None => match &was.fill {
                    Fill::Image { fit, .. } => *fit,
                    _ => Fit::Fill,
                },
                Some(f) => Fit::named(&f).ok_or_else(|| bad(c, format!("`fit` is fill, fit or stretch, not `{f}`")))?,
            };
            let id = match (string(c, p, "path")?, string(c, p, "picture")?) {
                (Some(_), Some(_)) => {
                    return Err(bad(c, "give `path`, a PNG, JPEG or WebP file, or `picture`, one the project holds; not both"));
                }
                (Some(path), None) => {
                    if ext(std::path::Path::new(&path)) == "pdf" {
                        return Err(bad(c, "a background is a PNG, JPEG or WebP picture, not a PDF"));
                    }
                    let (pic, _) = read_picture(c, s, &path, None, None)?;
                    let id = pic.id();
                    picture = Some(pic);
                    id
                }
                (None, Some(id)) if m.images.contains_key(&id) && !m.pdfs.contains_key(&id) => id,
                (None, Some(id)) => return Err(bad(c, format!("the project holds no picture `{id}`"))),
                (None, None) => match &was.fill {
                    Fill::Image { picture, .. } => picture.clone(),
                    _ => {
                        return Err(bad(
                            c,
                            "an image background needs `path`, a PNG, JPEG or WebP file, or `picture`, one the project holds",
                        ));
                    }
                },
            };
            Fill::Image { picture: id, fit }
        }
        Some(other) => return Err(bad(c, format!("`kind` is one of {}, not `{other}`", KINDS.join(", ")))),
    };
    let now = Background { fill, ground };
    let said = |b: &Background| json!({"view": view, "background": b});
    if now == was && picture.is_none() {
        return Ok(said(&now));
    }
    let model = s.model_mut();
    if let Some(pic) = picture {
        model.images.entry(pic.id()).or_insert(pic);
    }
    let view = match view {
        Some(v) => v,
        None => model.insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = model.elements.get_mut(view) {
        v3.background = now.clone();
    }
    Ok(json!({"view": view, "background": now}))
}

/// `[x, y, z]` in mm within the model's limits, or an error naming `key`.
pub(super) fn point3_req(c: &str, p: &Value, key: &str) -> Result<[f64; 3], String> {
    match p.get(key) {
        v if absent(v) => Err(bad(c, format!("`{key}` [x, y, z] is required"))),
        Some(v) => point3(v).ok_or_else(|| bad(c, format!("`{key}` must be a point [x, y, z] in mm, got {v}"))),
        None => Err(bad(c, format!("`{key}` [x, y, z] is required"))),
    }
}

pub(super) fn camera(s: &mut Session, p: &Value) -> R {
    let c = "camera";
    let m = &s.model;
    let eye_given = !absent(p.get("eye"));
    let target_given = !absent(p.get("target"));
    let view = p.get("view");
    let named_view = !absent(view);
    // The default 3D view asked for by name: it is made when it's first given a camera, as when its perspective is first
    // turned; nothing exists yet to look up.
    let default_3d = matches!(view, Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    // With a view and none of eye, target or lens, this reads the camera; it needs the view to exist. Otherwise the view is
    // where the camera goes: given, a new default `{3D}`, or a new camera view made below.
    let v = match view {
        Some(_) if named_view && !default_3d => {
            let id = view_param(c, m, p, false)?;
            if !matches!(m.elements.get(id), Some(Element::View3D(_))) {
                return Err(bad(c, format!("{} isn't a 3D view; a camera goes on a 3D view", view_title(m, id))));
            }
            Some(id)
        }
        Some(_) if named_view && default_3d => m.default_3d(),
        _ => None,
    };
    let base = v.or_else(|| m.default_3d()).and_then(|id| graphics::graphics_of(m, id)).map(|g| g.sun).unwrap_or_default();
    let sun = edited_sun(c, p, base)?;
    let reading = named_view && !eye_given && !target_given && absent(p.get("lens"));
    // A point given must be a point, by its name; one left out stays as the view has it (below).
    let eye = if eye_given { Some(point3_req(c, p, "eye")?) } else { None };
    let target = if target_given { Some(point3_req(c, p, "target")?) } else { None };
    let lens = num(c, p, "lens")?;
    let was = v.and_then(|id| match m.elements.get(id) {
        Some(Element::View3D(v3)) => v3.perspective.filter(|p| p.on).map(|p| p.lens),
        _ => None,
    });
    // Read: the camera as the view has it, with what its perspective says. Reading makes nothing: the default `{3D}`
    // before anything made it reads as a view with no camera yet.
    if reading {
        let (cam, pers, name) = match v.and_then(|id| m.elements.get(id)) {
            Some(Element::View3D(v3)) => (v3.camera, v3.perspective.map(|p| (p.on, p.lens)), v3.name.clone()),
            _ => (None, None, "{3D}".to_string()),
        };
        let (on, lens) = pers.unwrap_or((false, lens.unwrap_or(view3d::LENS)));
        let v = if sun != base {
            let id = v.unwrap_or_else(|| s.model_mut().insert(Element::View3D(View3D::default_view())));
            if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(id) {
                v3.graphics.sun = sun;
            }
            Some(id)
        } else {
            v
        };
        return Ok(
            json!({"view": v, "name": name, "eye": cam.map(|c| c.eye), "target": cam.map(|c| c.target), "lens": lens, "perspective": on, "sun":sun}),
        );
    }
    // Set: the points kept from the camera the view has when they are not given, so a lens alone (or one point) changes
    // just that; a view without a camera yet needs both. The eye is never on the target.
    let kept = v.and_then(|id| match m.elements.get(id) {
        Some(Element::View3D(v3)) => v3.camera,
        _ => None,
    });
    let (Some(eye), Some(target)) = (eye.or(kept.map(|k| k.eye)), target.or(kept.map(|k| k.target))) else {
        return Err(bad(c, "`eye` and `target` [x, y, z] are both required to set a camera"));
    };
    let across = (0..3).map(|k| eye[k] - target[k]).fold(0.0, |acc, d| acc + d * d).sqrt();
    if across <= TOL {
        return Err(bad(c, "the eye is on the target; give the camera two points a little apart"));
    }
    // Set: the lens kept from the view it lands on when not given.
    let lens = lens.or(was).unwrap_or(view3d::LENS);
    if !(view3d::MIN_LENS..=view3d::MAX_LENS).contains(&lens) {
        let (lo, hi) = (view3d::MIN_LENS, view3d::MAX_LENS);
        return Err(bad(c, format!("a {lens} mm lens is no camera's; a camera's lens is {lo} to {hi} mm")));
    }
    let set = crate::model::ViewCamera { eye, target };
    let id = match v {
        Some(id) => id,
        // The default `{3D}` when asked for and not made yet keeps its own name; a new camera view is named by number.
        None => {
            let mut next = View3D::default_view();
            if !default_3d {
                next.name = match string(c, p, "name")? {
                    Some(n) => n,
                    None => s.model.free_view_name(s.model.language.word("Camera"), true),
                };
            }
            let source = m.default_3d().and_then(|id| graphics::graphics_of(m, id)).map(|g| g.resolved(m));
            next.graphics = Graphics::for_camera(source.as_deref());
            if let Some(Element::View3D(view)) = m.default_3d().and_then(|id| m.elements.get(id)) {
                next.display = view.display;
            }
            next.camera = Some(set);
            s.model_mut().insert(Element::View3D(next))
        }
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(id) {
        v3.camera = Some(set);
        v3.graphics.sun = sun;
        v3.perspective = Some(Perspective { lens, on: true });
    }
    Ok(
        json!({"view": id, "id": id, "name": s.model.view_name(id), "eye": eye, "target": target, "lens": lens, "perspective": true,"sun":sun}),
    )
}

pub(super) fn work_plane(s: &mut Session, p: &Value) -> R {
    let c = "work_plane";
    only(c, p, &["view", "level", "offset", "points", "surface", "name", "ref_plane", "dissociate"])?;
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(c, format!("{} isn't a 3D view; only a 3D view has a work plane to set", view_title(m, v))));
        }
        Some(v)
    };
    let offset = num(c, p, "offset")?;
    let points = match p.get("points") {
        v if absent(v) => None,
        Some(v) => Some(
            serde_json::from_value::<[[f64; 3]; 3]>(v.clone())
                .map_err(|_| bad(c, format!("`points` are three points [[x, y, z], [x, y, z], [x, y, z]] in mm, not {v}")))?,
        ),
        None => None,
    };
    let surface = match p.get("surface") {
        v if absent(v) => None,
        Some(v) => Some(serde_json::from_value::<Surface>(v.clone()).map_err(|e| {
            bad(c, format!("`surface` is {{point: [x, y, z], normal: [x, y, z]}}, a point of it in mm and the way it faces: {e}"))
        })?),
        None => None,
    };
    let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    // By name, as the Work Plane dialog's Name lists them; a reference plane of the project by name, id or GUID.
    let named = string(c, p, "name")?.map(|n| crate::workplane::by_name(m, &n).map_err(|e| bad(c, e))).transpose()?;
    let ref_plane = match p.get("ref_plane") {
        v if absent(v) => None,
        Some(v) => {
            let id = match v {
                Value::String(n) if Guid::parse(n).is_none() => m
                    .rare("refplane")
                    .into_iter()
                    .find(|id| matches!(m.elements.get(*id), Some(Element::RefPlane(rp)) if rp.name == *n))
                    .ok_or_else(|| bad(c, format!("no reference plane named `{n}`")))?,
                v => element_id(c, m, v)?,
            };
            match m.elements.get(id) {
                Some(Element::RefPlane(_)) => Some(m.guid(id)),
                Some(e) => return Err(bad(c, format!("`ref_plane`: {} {id} isn't a reference plane", e.category()))),
                None => return Err(bad(c, format!("no element {id}"))),
            }
        }
        None => None,
    };
    let dissociate = flag(c, p, "dissociate")?;
    let given = [level.is_some(), points.is_some(), surface.is_some(), named.is_some(), ref_plane.is_some()];
    if given.iter().filter(|g| **g).count() > 1 {
        return Err(bad(c, "give only one of `level`, `points`, `surface`, `name` and `ref_plane`: a work plane is on one of them"));
    }
    if dissociate && given.iter().any(|g| *g) {
        return Err(bad(c, "`dissociate` keeps the work plane where it is: give it without a new plane"));
    }
    let plane = if dissociate {
        let now = m.work_plane(view);
        let Some(wp) = now.dissociated(m) else {
            return Err(bad(
                c,
                format!("the work plane, {}, follows no reference plane: there's nothing to dissociate it from", now.name(m)),
            ));
        };
        Some(WorkPlane { offset: offset.unwrap_or(wp.offset), ..wp })
    } else if let Some(wp) = named {
        Some(WorkPlane { offset: offset.unwrap_or(0.0), ..wp })
    } else if let Some(g) = ref_plane {
        Some(WorkPlane { ref_plane: Some(g), offset: offset.unwrap_or(0.0), ..WorkPlane::default() })
    } else if level.is_some() || points.is_some() || surface.is_some() {
        Some(WorkPlane { level, offset: offset.unwrap_or(0.0), points: points.map(Box::new), surface, ref_plane: None })
    } else {
        offset.map(|offset| WorkPlane { offset, ..m.work_plane(view) })
    };
    let resolved = plane.as_ref().map_or_else(|| m.work_plane(view).resolve(m), |wp| wp.resolve(m)).map_err(|e| bad(c, e))?;
    let v = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    if let Some(Element::View3D(v3)) = s.model_mut().elements.get_mut(v) {
        v3.work_plane = plane;
    }
    // On a reference plane, its snapshot where it is now, as after every command.
    s.model_mut().settle_work_planes();
    let wp = s.model.work_plane(Some(v));
    let level = wp.level.and_then(|g| s.model.elements.id(g));
    let ref_plane = wp.ref_plane.and_then(|g| s.model.elements.id(g));
    let z = resolved.over_plan().map(|p| p.z);
    Ok(json!({
        "view": v, "name": wp.name(&s.model), "level": level, "ref_plane": ref_plane, "offset": wp.offset, "points": wp.points,
        "surface": wp.surface, "origin": resolved.origin, "normal": resolved.normal, "z": z, "slope": resolved.slope(),
    }))
}

pub(super) fn set_graphics(m: &mut Model, view: impl Key, g: Graphics) {
    if let Some(slot) = m.elements.get_mut(view).and_then(graphics::graphics_mut) {
        *slot = g;
    }
}

pub(super) fn view_template(s: &mut Session, p: &Value) -> R {
    let c = "template";
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if flag(c, p, "delete")? {
        let m = s.model_mut();
        if m.view_templates.remove(&name).is_none() {
            return Err(bad(c, format!("there's no view template `{name}`")));
        }
        // Its views keep their own settings; they follow nothing now.
        for g in m.elements.values_mut().filter_map(graphics::graphics_mut) {
            if g.template.as_ref() == Some(&name) {
                g.template = None;
            }
        }
        return Ok(json!({"name": name, "deleted": true}));
    }
    let m = &s.model;
    let was = m.view_templates.get(&name).cloned();
    let keys = [
        "from",
        "like",
        "kind",
        "controls",
        "view_range",
        "hide",
        "show",
        "categories",
        "filters",
        "reset",
        "hide_elements",
        "show_elements",
        "elements",
        "phase",
        "phase_filter",
        "options",
        "scale",
        "detail",
        "visual_style",
        "background_grid",
        "stairs",
    ];
    let makes = keys.iter().any(|k| !absent(p.get(k))) || p.get("template").is_some();
    if was.is_none() && !makes {
        let there: Vec<&str> = m.view_templates.keys().map(String::as_str).collect();
        return Err(bad(
            c,
            format!("there's no view template `{name}`; make one with `from` (a view), or `controls`{}", known_names(&there)),
        ));
    }
    let mut t = match (&was, name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m.view_templates.get(&like).cloned().ok_or_else(|| {
            let there: Vec<&str> = m.view_templates.keys().map(String::as_str).collect();
            bad(c, format!("there's no view template `{like}` to start from{}", known_names(&there)))
        })?,
        (None, None) => ViewTemplate { controls: Group::ALL.into_iter().collect(), ..ViewTemplate::default() },
    };
    match p.get("kind") {
        None => {}
        Some(Value::Null) => t.kind = None,
        Some(v) => {
            t.kind = Some(
                serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`kind` is plan, section or 3d, or null for any, not {v}")))?,
            );
        }
    }
    // Made from a view: what its graphics and its plan's view range are now.
    if !absent(p.get("from")) {
        let view = view_param(c, m, &json!({"view": p["from"]}), false)?;
        let own = graphics::graphics_of(m, view).ok_or_else(|| {
            bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view; templates are made from those", view_title(m, view)))
        })?;
        let resolved = own.resolved(m);
        t.graphics = Graphics {
            categories: resolved.categories.clone(),
            filters: resolved.filters.clone(),
            phase: resolved.phase.clone(),
            phase_filter: resolved.phase_filter.clone(),
            options: resolved.options.clone(),
            scale: resolved.scale,
            detail: resolved.detail,
            style: resolved.style,
            background_grid: resolved.background_grid,
            stairs: resolved.stairs,
            ..Graphics::default()
        };
        t.view_range = match m.elements.get(view) {
            // Measured from the view's own level where it names one: a template serves every storey.
            Some(Element::Level(_) | Element::PlanView(_)) => {
                let level = m.plan_level(view).map(|l| m.guid(l)).unwrap_or_default();
                Some(crate::view_range::relative(m, level, &m.view_range_of(view)))
            }
            _ => None,
        };
        t.kind = m.elements.get(view).and_then(graphics::ViewKind::of);
    }
    match p.get("controls") {
        v if absent(v) => {}
        Some(v) => {
            t.controls = serde_json::from_value(v.clone()).map_err(|e| {
                bad(
                    c,
                    format!(
                        "`controls` is a list of what it controls: {}: {e}",
                        Group::ALL.map(|g| serde_json::to_string(&g).unwrap_or_default()).join(", ")
                    ),
                )
            })?;
        }
        None => {}
    }
    match p.get("view_range") {
        v if absent(v) => {}
        Some(v @ Value::Object(_)) => {
            let mut now = serde_json::to_value(t.view_range.unwrap_or_default()).unwrap_or_default();
            merge_range(&mut now, v);
            t.view_range = Some(serde_json::from_value(now).map_err(|e| bad(c, format!("`view_range`: {e}")))?);
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`view_range` is {{top?, cut?, bottom?, depth?}} in mm and {{top_from?, bottom_from?, depth_from?}}, not {v}"),
            ));
        }
        None => {}
    }
    edit_graphics(c, m, p, &mut t.graphics, true)?;
    if let Some(scale) = scale_param(c, p)? {
        t.graphics.scale = Some(scale);
    }
    t.graphics.detail = detail_param(c, p)?.unwrap_or(t.graphics.detail);
    t.graphics.style = style_param(c, p, "visual_style")?.unwrap_or(t.graphics.style);
    // How its plans show stairs: what each level shows, merged into what it says now; null, as each stair's type says.
    match p.get("stairs") {
        None => {}
        Some(Value::Null) => t.graphics.stairs = None,
        Some(v @ Value::Object(given)) => {
            let mut all = serde_json::to_value(t.graphics.stairs.unwrap_or_default()).map_err(|e| bad(c, e))?;
            for (k, w) in given {
                all[k] = w.clone();
            }
            t.graphics.stairs = Some(serde_json::from_value(all).map_err(|_| {
                bad(c, format!("`stairs` is {{below?, same?, above?}}, each a way `stair_display` takes, or null for each type's, not {v}"))
            })?);
        }
        Some(v) => return Err(bad(c, format!("`stairs` is {{below?, same?, above?}} or null, not {v}"))),
    }
    if was.as_ref() != Some(&t) {
        s.model_mut().view_templates.insert(name.clone(), t.clone());
        t.check(&s.model).map_err(|e| bad(c, e))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            let m = s.model_mut();
            if m.view_templates.contains_key(&to) {
                return Err(bad(c, format!("there's already a view template `{to}`")));
            }
            m.view_templates.remove(&name);
            m.view_templates.insert(to.clone(), t.clone());
            rename_entry(m, &LibKind::ViewTemplate, &name, &to);
            to
        }
        _ => name,
    };
    let m = &s.model;
    let mut reply = graphics_reply(&t.graphics);
    reply["name"] = json!(name);
    reply["kind"] = json!(t.kind);
    reply["controls"] = json!(t.controls);
    reply["view_range"] = json!(t.view_range);
    reply["stairs"] = t.graphics.stairs.map_or(json!("by type"), |w| json!(w));
    reply["views"] = json!(
        m.elements
            .iter()
            .filter(|(_, e)| graphics::graphics_of_element(e).is_some_and(|g| g.template.as_ref() == Some(&name)))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
    );
    Ok(reply)
}

pub(super) fn view_filter(s: &mut Session, p: &Value) -> R {
    let c = "filter";
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    if flag(c, p, "delete")? {
        let m = s.model_mut();
        if m.view_filters.remove(&name).is_none() {
            return Err(bad(c, format!("there's no view filter `{name}`")));
        }
        for e in m.elements.values_mut() {
            if let Some(g) = graphics::graphics_mut(e) {
                g.filters.retain(|a| a.filter != name);
            }
        }
        for t in m.view_templates.values_mut() {
            t.graphics.filters.retain(|a| a.filter != name);
        }
        return Ok(json!({"name": name, "deleted": true}));
    }
    let was = s.model.view_filters.get(&name).cloned();
    let mut f = was.clone().unwrap_or_default();
    match p.get("categories") {
        v if absent(v) => {
            if was.is_none() {
                return Err(bad(c, "a new filter needs `categories`, [\"walls\", \"doors\"…]"));
            }
        }
        Some(Value::Array(a)) if a.len() <= 32 => {
            f.categories = a
                .iter()
                .map(|v| {
                    let given = v.as_str().ok_or_else(|| bad(c, format!("`categories`: {v} is not a category")))?;
                    let name = category(given);
                    if schedule::categories().contains(&name.as_str()) {
                        Ok(name)
                    } else {
                        Err(bad(
                            c,
                            format!("`{given}` isn't a category filters pick from; there are: {}", schedule::categories().join(", ")),
                        ))
                    }
                })
                .collect::<Result<_, _>>()?;
            f.categories.sort();
            f.categories.dedup();
        }
        Some(v) => return Err(bad(c, format!("`categories` is a list of categories, [\"walls\", \"doors\"…], not {v}"))),
        None => {}
    }
    match p.get("rules") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= schedule::MAX_FIELDS => {
            f.rules = a
                .iter()
                .map(|r| serde_json::from_value(r.clone()).map_err(|e| bad(c, format!("rule {r}: {e}"))))
                .collect::<Result<_, _>>()?;
        }
        Some(v) => return Err(bad(c, format!("`rules` is [{{field, op, value}}, …] (up to {}), not {v}", schedule::MAX_FIELDS))),
        None => {}
    }
    if was.as_ref() != Some(&f) {
        s.model_mut().view_filters.insert(name.clone(), f.clone());
        // Refused here, not only by the check after, so it names the command.
        f.check(&s.model).map_err(|e| bad(c, e))?;
    }
    Ok(json!({"name": name, "categories": f.categories, "rules": f.rules, "matches": f.matching(&s.model)}))
}

/// A name as a command takes it: text, trimmed, 1 to `MAX_TEXT` characters.
pub(super) fn name_of(c: &str, v: &Value, what: &str) -> Result<String, String> {
    match v.as_str().map(str::trim) {
        Some(n) if !n.is_empty() && n.chars().count() <= MAX_TEXT => Ok(n.to_string()),
        _ => Err(bad(c, format!("{what} is a name of 1 to {MAX_TEXT} characters, not {v}"))),
    }
}

/// `key` of `p` as an optional name: none when absent or null.
pub(super) fn name_opt(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => name_of(c, v, &format!("`{key}`")).map(Some),
        None => Ok(None),
    }
}

pub(super) fn view_phases(s: &mut Session, p: &Value) -> R {
    let c = "phase";
    let name = name_opt(c, p, "name")?;
    let (before, after) = (name_opt(c, p, "before")?, name_opt(c, p, "after")?);
    let rename = match p.get("rename") {
        None => None,
        Some(v) => Some(name_of(c, v, "`rename`")?),
    };
    let into = name_opt(c, p, "into")?;
    let delete = flag(c, p, "delete")?;
    let now = match p.get("now") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(n)) => Some(Some(n.clone())),
        Some(v) => return Err(bad(c, format!("`now` is a phase's name, or null, not {v}"))),
    };
    let known = |m: &Model, n: &str| -> Result<usize, String> {
        phasing::index(m, n).ok_or_else(|| bad(c, format!("no phase `{n}` (there are: {})", m.phases.join(", "))))
    };
    if let Some(name) = &name {
        let m = &s.model;
        let held = phasing::holds_phase(m, s.phase.as_deref(), name) || s.demolish.as_ref() == Some(name);
        if delete {
            known(m, name)?;
            if m.phases.len() == 1 {
                return Err(bad(c, format!("`{name}` is the project's only phase; a project has one at least")));
            }
            if let Some(to) = &into {
                if to == name {
                    return Err(bad(c, "`into` is another phase than the one that goes"));
                }
                known(m, to)?;
            } else if held {
                return Err(bad(c, format!("`{name}` is in use: say `into` which phase takes its elements and views")));
            }
            let m = s.model_mut();
            // What was made in the first phase holds no value: name it, so it goes where the others go.
            if m.phases.first() == Some(name) {
                phasing::pin_first(m);
            }
            m.phases.retain(|x| x != name);
            if let Some(to) = &into {
                phasing::move_phase(m, name, Some(to));
            }
            if s.phase.as_ref() == Some(name) {
                s.phase = into.clone();
            }
            if s.demolish.as_ref() == Some(name) {
                s.demolish = into;
            }
        } else if let Some(to) = &rename {
            known(m, name)?;
            if to != name && m.phases.contains(to) {
                return Err(bad(c, format!("there's a phase `{to}` already")));
            }
            let m = s.model_mut();
            if let Some(slot) = m.phases.iter_mut().find(|x| *x == name) {
                *slot = to.clone();
            }
            m.library.renamed(&LibKind::Phase, name, to);
            phasing::move_phase(m, name, Some(to));
            if s.phase.as_ref() == Some(name) {
                s.phase = Some(to.clone());
            }
            if s.demolish.as_ref() == Some(name) {
                s.demolish = Some(to.clone());
            }
        } else {
            if m.phases.contains(name) {
                return Err(bad(c, format!("there's a phase `{name}` already; rename or delete it")));
            }
            if before.is_some() && after.is_some() {
                return Err(bad(c, "`before` and `after` are two ways to say where; give one"));
            }
            let at = match (&before, &after) {
                (Some(b), _) => known(m, b)?,
                (_, Some(a)) => known(m, a)? + 1,
                _ => m.phases.len(),
            };
            let m = s.model_mut();
            // What holds no value was made in the first phase: a new first must not take it.
            if at == 0 {
                phasing::pin_first(m);
            }
            m.phases.insert(at, name.clone());
        }
    } else if rename.is_some() || delete || into.is_some() || before.is_some() || after.is_some() {
        return Err(bad(c, "`name` is required: the phase to rename, delete, or add"));
    }
    match p.get("overrides") {
        v if absent(v) => {}
        Some(Value::Object(o)) => {
            for (key, patch) in o {
                let status: phasing::Status = serde_json::from_value(json!(key))
                    .map_err(|_| bad(c, format!("`overrides`: `{key}` isn't a status: new, existing, demolished or temporary")))?;
                let now = s.model.phase_overrides.get(&status).cloned();
                let over = if patch.is_null() {
                    Override::default()
                } else {
                    merged_override(c, &format!("the {key} phase"), now.as_ref(), patch)?
                };
                let m = s.model_mut();
                if over.is_empty() {
                    m.phase_overrides.remove(&status);
                } else {
                    m.phase_overrides.insert(status, over);
                }
            }
        }
        Some(v) => return Err(bad(c, format!("`overrides` is {{status: override}}, not {v}"))),
        None => {}
    }
    if let Some(now) = now {
        if let Some(n) = &now {
            known(&s.model, n)?;
        }
        // A phase chosen is where things are made and stand: what a renovation status took down, no longer.
        (s.phase, s.demolish) = (now, None);
    }
    let m = &s.model;
    Ok(json!({"phases": m.phases, "now": s.phase, "overrides": m.phase_overrides}))
}

pub(super) fn renovation(s: &mut Session, p: &Value) -> R {
    let c = "renovation";
    let new = name_opt(c, p, "phase")?;
    let (existing, at) = phasing::renovation_phases(&s.model, new.as_deref()).map_err(|e| bad(c, e))?;
    let status = match p.get("status") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_str() {
            Some("new") => Some(Some(phasing::Status::New)),
            Some("existing") => Some(Some(phasing::Status::Existing)),
            Some("demolished") => Some(Some(phasing::Status::Demolished)),
            _ => return Err(bad(c, format!("`status` is existing, demolished or new, or null to follow the view, not {v}"))),
        },
    };
    let ids = if p.get("ids").is_some() || p.get("id").is_some() { Some(ids_param(c, &s.model, p)?) } else { None };
    let phase_name = |i: usize| s.model.phases.get(i).cloned();
    let (existing_name, new_name) = (phase_name(existing), phase_name(at));
    match (&ids, status) {
        (Some(_), Some(None)) => return Err(bad(c, "`status` is the one to give the elements: existing, demolished or new")),
        (Some(ids), Some(Some(status))) => {
            let m = s.model_mut();
            for id in ids {
                phasing::give_status(m, *id, status, at).map_err(|e| bad(c, e))?;
            }
        }
        (None, Some(status)) => {
            (s.phase, s.demolish) = match status {
                None => (None, None),
                Some(status) => phasing::drawn_in(&s.model, status, new.as_deref()).map_err(|e| bad(c, e))?,
            };
        }
        (_, None) => {}
    }
    let m = &s.model;
    let drawing = match (&s.phase, &s.demolish) {
        (None, None) => None,
        (made, down) => {
            let made = made.as_deref().map_or(Some(0), |n| phasing::index(m, n));
            let down = down.as_deref().and_then(|n| phasing::index(m, n));
            made.and_then(|made| phasing::status_at(made, down.filter(|d| *d >= made), at))
        }
    };
    let mut reply = json!({
        "status": drawing.map(phasing::Status::name), "now": s.phase, "demolish": s.demolish,
        "existing_phase": existing_name, "new_phase": new_name,
    });
    if let Some(ids) = ids {
        let of = |id: &Id| m.elements.get(*id).and_then(|e| phasing::status(m, e, at)).map(phasing::Status::name);
        let statuses: Vec<Option<&str>> = ids.iter().map(of).collect();
        let selection = match statuses.split_first() {
            Some((first, rest)) if rest.iter().all(|x| x == first) => json!(first),
            Some(_) => json!("mixed"),
            None => Value::Null,
        };
        reply["elements"] = ids.iter().zip(&statuses).map(|(id, st)| json!({"id": id, "status": st})).collect();
        reply["selection"] = selection;
    }
    Ok(reply)
}

pub(super) fn view_phase_filter(s: &mut Session, p: &Value) -> R {
    let c = "phase_filter";
    let name = name_opt(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required"))?;
    let m = &s.model;
    if flag(c, p, "delete")? {
        if !m.phase_filters.contains_key(&name) {
            return Err(bad(c, format!("there's no phase filter `{name}`")));
        }
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| graphics::graphics_of_element(e).is_some_and(|g| g.phase_filter.as_ref() == Some(&name)))
        {
            return Err(bad(c, format!("`{name}` is the phase filter of {}; give it another first", view_title(m, *id))));
        }
        if let Some(t) = m.view_templates.iter().find(|(_, t)| t.graphics.phase_filter.as_ref() == Some(&name)) {
            return Err(bad(c, format!("`{name}` is the phase filter of view template `{}`; give it another first", t.0)));
        }
        if m.project_layers
            .overrides
            .drawing_filters
            .values()
            .chain(m.project_layers.overrides.element_filters.values())
            .any(|n| n == &name)
        {
            return Err(bad(c, "renovation filter used by a drawing"));
        }
        s.model_mut().phase_filters.remove(&name);
        return Ok(json!({"name": name, "deleted": true}));
    }
    let mut f = m.phase_filters.get(&name).cloned().unwrap_or_default();
    for status in phasing::Status::ALL {
        match p.get(status.name()) {
            v if absent(v) => {}
            Some(v) => {
                let how = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, format!("`{}` is by-category, overridden or not-displayed, not {v}", status.name())))?;
                f.set(status, how);
            }
            None => {}
        }
    }
    if m.phase_filters.get(&name) != Some(&f) {
        s.model_mut().phase_filters.insert(name.clone(), f.clone());
    }
    Ok(json!({"name": name, "filter": f}))
}

pub(super) fn design_options(s: &mut Session, p: &Value) -> R {
    let c = "option";
    let set = name_opt(c, p, "set")?;
    let now = match p.get("now") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(n)) => Some(Some(n.clone())),
        Some(v) => return Err(bad(c, format!("`now` is `set: option`, or null, not {v}"))),
    };
    let Some(set) = set else {
        let Some(now) = now else { return Err(bad(c, "`set` is required: the design option set to make, change, rename or delete")) };
        if let Some(n) = &now
            && !phasing::option_exists(&s.model, n)
        {
            return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
        }
        s.option = now;
        return Ok(json!({"now": s.option}));
    };
    let m = &s.model;
    let mine = |key: &str| name_opt(c, p, key);
    let (option, rename) = (mine("option")?, mine("rename")?);
    let (primary, delete, accept) = (mine("primary")?, flag(c, p, "delete")?, flag(c, p, "accept")?);
    let options: Option<Vec<String>> = match p.get("options") {
        v if absent(v) => None,
        Some(Value::Array(a)) if a.len() <= phasing::MAX_OPTIONS => {
            Some(a.iter().map(|v| name_of(c, v, "an option")).collect::<Result<_, _>>()?)
        }
        Some(v) => return Err(bad(c, format!("`options` is a list of up to {} names, not {v}", phasing::MAX_OPTIONS))),
        None => None,
    };
    let exists = m.option_sets.get(&set).cloned();
    if set.contains(':') {
        return Err(bad(c, format!("set `{set}`: a name has no colon in it")));
    }
    if let Some(list) = &options {
        if list.is_empty() {
            return Err(bad(c, format!("set `{set}`: `options` names at least one option, not none")));
        }
        for (i, o) in list.iter().enumerate() {
            if o.contains(':') {
                return Err(bad(c, format!("set `{set}`: option `{o}`: a name has no colon in it")));
            }
            if list[..i].contains(o) {
                return Err(bad(c, format!("set `{set}` has option `{o}` twice")));
            }
        }
    }
    // Delete and accept: what is in the set goes, or the primary's stays.
    if delete || accept {
        let existing = exists.ok_or_else(|| {
            bad(c, format!("no design option set `{set}`{}", known_names(&m.option_sets.keys().map(String::as_str).collect::<Vec<_>>())))
        })?;
        let keep = accept.then(|| existing.primary.clone());
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        for o in &existing.options {
            let held = phasing::holders(m, phasing::OPTION, &format!("{set}: {o}"));
            if keep.as_ref() == Some(o) { kept.extend(held) } else { gone.extend(held) }
        }
        let deleted = if gone.is_empty() { json!([]) } else { delete_elements(s, &gone)? };
        let m = s.model_mut();
        for id in kept {
            if let Some(params) = m.elements.get_mut(id).and_then(Element::params_mut) {
                params.remove(phasing::OPTION);
            }
        }
        m.option_sets.remove(&set);
        phasing::forget_set(m, &set);
        if s.option.as_deref().is_some_and(|o| o.starts_with(&format!("{set}: "))) {
            s.option = None;
        }
        return Ok(json!({"set": set, "deleted": deleted}));
    }
    // Rename the set, or one of its options.
    if let Some(to) = rename {
        let existing = exists.ok_or_else(|| bad(c, format!("no design option set `{set}`")))?;
        if to.contains(':') {
            return Err(bad(c, format!("`{to}`: a name has no colon in it")));
        }
        match option {
            Some(o) => {
                if !existing.options.contains(&o) {
                    return Err(bad(c, format!("set `{set}` has no option `{o}` (there are: {})", existing.options.join(", "))));
                }
                if to != o && existing.options.contains(&to) {
                    return Err(bad(c, format!("set `{set}` has an option `{to}` already")));
                }
                let m = s.model_mut();
                phasing::rename_option(m, &set, &o, &to);
                if s.option.as_deref() == Some(&format!("{set}: {o}")) {
                    s.option = Some(format!("{set}: {to}"));
                }
            }
            None => {
                if to != set && s.model.option_sets.contains_key(&to) {
                    return Err(bad(c, format!("there's a design option set `{to}` already")));
                }
                phasing::rename_set(s.model_mut(), &set, &to);
                if let Some(rest) = s.option.as_deref().and_then(|o| o.strip_prefix(&format!("{set}: "))) {
                    s.option = Some(format!("{to}: {rest}"));
                }
                let m = &s.model;
                let set = m.option_sets.get(&to).cloned();
                if let Some(now) = now {
                    if let Some(n) = &now
                        && !phasing::option_exists(m, n)
                    {
                        return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
                    }
                    s.option = now;
                }
                return Ok(json!({"set": to, "options": set.as_ref().map(|x| &x.options), "primary": set.map(|x| x.primary)}));
            }
        }
    } else if options.is_some() || primary.is_some() || exists.is_none() {
        // Make the set, or change its options and its primary.
        let new_options = match (&options, &exists) {
            (Some(list), _) => list.clone(),
            (None, Some(e)) => e.options.clone(),
            (None, None) => {
                return Err(bad(
                    c,
                    format!("design option set `{set}` doesn't exist: make it with `options`, [\"Option 1\", \"Option 2\"]"),
                ));
            }
        };
        let new_primary = primary
            .or_else(|| exists.as_ref().map(|e| e.primary.clone()).filter(|x| new_options.contains(x)))
            .unwrap_or_else(|| new_options.first().cloned().unwrap_or_default());
        let made = phasing::OptionSet { options: new_options, primary: new_primary };
        // An option with elements in it can't go.
        if let Some(old) = &exists
            && let Some(o) = old
                .options
                .iter()
                .find(|o| !made.options.contains(o) && !phasing::holders(&s.model, phasing::OPTION, &format!("{set}: {o}")).is_empty())
        {
            return Err(bad(
                c,
                format!("option `{o}` has elements in it; move them (modify {{params}}) or `accept`/`delete` the set first"),
            ));
        }
        let m = s.model_mut();
        if let Some(old) = &exists {
            for o in old.options.iter().filter(|o| !made.options.contains(o)) {
                phasing::forget_option(m, &set, o);
            }
        }
        m.option_sets.insert(set.clone(), made);
    }
    if let Some(now) = now {
        if let Some(n) = &now
            && !phasing::option_exists(&s.model, n)
        {
            return Err(bad(c, format!("`now` is `set: option`, one the project has; `{n}` isn't")));
        }
        s.option = now;
    }
    let made = s.model.option_sets.get(&set).cloned();
    Ok(json!({"set": set, "options": made.as_ref().map(|x| &x.options), "primary": made.map(|x| x.primary), "now": s.option}))
}

/// Delete elements `ids` as the `delete` command does: what hangs on them goes too. The reply's ids.
pub(crate) fn delete_elements(s: &mut Session, ids: &[Id]) -> Result<Value, String> {
    delete(s, &json!({"ids": ids})).map(|r| r["deleted"].clone())
}

pub(super) fn measure(_: &mut Session, p: &Value) -> R {
    let c = "measure";
    let r = snap::ruler(point_req(c, p, "from")?, point_req(c, p, "to")?);
    let to = |x: f64, k: f64| (x * k).round() / k + 0.0;
    Ok(json!({"length": to(r.length, 100.0), "dx": to(r.dx, 100.0), "dy": to(r.dy, 100.0), "angle": to(r.angle, 1e4)}))
}
