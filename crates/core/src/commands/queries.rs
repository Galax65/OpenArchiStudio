//! What agents ask of the project: `inspect` and `elements`.

use super::*;

pub(super) fn inspect(s: &mut Session, p: &Value) -> R {
    let c = "inspect";
    only(c, p, &["brief"])?;
    // `brief`: everything but the library, whose maps are most of the answer and are its size here instead. A
    // plugin pays for every byte of the answer in fuel, so a summary that needs no type or material asks for this.
    let brief = p.get("brief").and_then(Value::as_bool).unwrap_or(false);
    let m = &s.model;
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for e in m.elements.values() {
        *counts.entry(e.category()).or_default() += 1;
    }
    let levels: Vec<Value> = m.levels().iter().map(|(id, l)| json!({"id": id, "name": l.name, "elevation": l.elevation})).collect();
    let area = crate::codes::checks::RoomAreaStatus::of(m, &m.rules::<crate::codes::checks::RoomRules>());
    let warnings = m.warnings();
    let circuits: Vec<Value> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Circuit(_))).map(|(id, _)| element_json(m, *id)).collect();
    let panel_schedules: Vec<Value> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::PanelSchedule(_))).map(|(id, _)| element_json(m, *id)).collect();
    let mut out = json!({
        "name": m.name, "units": "mm", "project_units": m.units.name(), "room_area": m.room_area.name(), "room_area_code": area.code, "room_area_agrees": area.agrees, "language": m.language.code(), "standard": m.standard_code().unwrap_or("iso"), "custom": matches!(m.standard, Some(crate::standards::StandardRef::Custom(_))), "adopt_dimension_types": m.adopt_dimension_types, "path": s.path, "levels": levels,
        "counts": counts,
        "warnings": warnings,
        "circuits": circuits, "demand_factors": m.demand_factors, "panel_schedules": panel_schedules,
        "history": s.history(),
    });
    if brief {
        let types = m.types.wall.len()
            + m.types.floor.len()
            + m.types.toposolid.len()
            + m.types.door.len()
            + m.types.window.len()
            + m.types.column.len()
            + m.types.roof.len()
            + m.types.ceiling.len()
            + m.types.shell.len()
            + m.types.railing.len()
            + m.types.framing.len()
            + m.types.opening_surround.len()
            + m.types.structural_column.len()
            + m.types.footing.len()
            + m.types.runs.values().map(BTreeMap::len).sum::<usize>();
        out["library"] = json!({
            "types": types, "materials": m.materials.len(), "objects": m.objects.len(),
            "parameters": m.parameters.len(), "images": m.images.len(),
        });
        return Ok(out);
    }
    out["types"] = json!(m.types);
    out["materials"] = json!(m.materials);
    out["images"] = images(m);
    out["objects"] = object_index(m);
    out["parameters"] = json!(m.parameters);
    out["view_filters"] = json!(m.view_filters);
    out["view_templates"] = json!(m.view_templates);
    out["phases"] = json!(m.phases);
    out["phase_filters"] = json!(m.phase_filters);
    out["phase_overrides"] = json!(m.phase_overrides);
    out["option_sets"] = json!(m.option_sets);
    out["voltages"] = json!(m.voltages);
    out["distribution_systems"] = json!(m.distribution_systems);
    out["wire_types"] = json!(m.wire_types);
    Ok(out)
}

/// `v` as a number: one, or a number written as text (`"300"`, `"2.5"`).
pub(super) fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Whether `v` is a value a field holding `kind` can hold: text, a number, or yes or no.
pub(super) fn value_fits(kind: schedule::Kind, v: &Value) -> bool {
    match (kind, v) {
        (schedule::Kind::Text, Value::String(s)) => s.chars().count() <= MAX_TEXT,
        (schedule::Kind::YesNo, Value::Bool(_)) => true,
        (schedule::Kind::Text | schedule::Kind::YesNo, _) => false,
        (_, v) => number(v).is_some_and(|x| x.is_finite() && x.abs() <= MAX_COORD),
    }
}

/// Whether a field holding `held` is the value `wanted`, as a schedule compares them: text in any
/// case, numbers (or numbers written as text) equal, yes or no.
pub(super) fn holds(kind: schedule::Kind, held: &Value, wanted: &Value) -> bool {
    match (kind, wanted) {
        (schedule::Kind::Text, Value::String(s)) => held.as_str().is_some_and(|h| h.to_lowercase() == s.to_lowercase()),
        (schedule::Kind::YesNo, Value::Bool(b)) => held.as_bool() == Some(*b),
        (schedule::Kind::Text | schedule::Kind::YesNo, _) => false,
        _ => number(held).zip(number(wanted)).is_some_and(|(a, b)| a == b),
    }
}

pub(super) fn elements(s: &mut Session, p: &Value) -> R {
    let c = "elements";
    let m = &s.model;
    let cat = string(c, p, "category")?.map(|k| category(&k));
    let level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    // The element whose hosted elements are wanted: what a door, a window, a component, a bar or a railing says is its host.
    let host = match p.get("host") {
        v if absent(v) => None,
        Some(v) => Some(element_id(c, m, v)?),
        None => None,
    };
    // The room whose components are wanted: those its volume holds, as the `room` an element's JSON shows.
    let room = match p.get("room") {
        v if absent(v) => None,
        Some(v) => Some(element_id(c, m, v)?),
        None => None,
    };
    if let Some(r) = room
        && !matches!(m.elements.get(r), Some(Element::Room(_)))
    {
        let what = m.elements.get(r).map_or("not an element", |e| e.category());
        return Err(bad(c, format!("`room` must name a room, and {r} is a {what}")));
    }
    let (limit, offset) = (count_opt(c, p, "limit", 500)?, count_opt(c, p, "offset", 0)?);
    // A field of a schedule of the category, and the value it holds.
    let field = string(c, p, "field")?.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
    let value = match p.get("value") {
        None | Some(Value::Null) => None,
        Some(v @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => Some(v.clone()),
        Some(v) => return Err(bad(c, format!("`value` is a value as a field holds it, not {v}"))),
    };
    if value.is_some() && field.is_none() {
        return Err(bad(c, "`value` needs a `field`: the field whose value it is"));
    }
    let kinds: Option<(String, BTreeMap<String, schedule::Kind>)> = match &field {
        None => None,
        Some(name) => {
            let mut kinds = BTreeMap::new();
            if let Some(k) = &cat {
                match schedule::fields(m, k).into_iter().find(|(n, _)| n == name) {
                    Some((_, kind)) => {
                        kinds.insert(k.clone(), kind);
                    }
                    None => return Err(bad(c, format!("a {k} has no field `{name}`"))),
                }
            } else {
                for k in schedule::all_categories() {
                    if let Some((_, kind)) = schedule::fields(m, k).into_iter().find(|(n, _)| n == name) {
                        kinds.insert(k.to_string(), kind);
                    }
                }
                if kinds.is_empty() {
                    return Err(bad(c, format!("no category has a field `{name}`")));
                }
            }
            Some((name.clone(), kinds))
        }
    };
    if let (Some((name, kinds)), Some(v)) = (&kinds, &value)
        && !kinds.values().any(|k| value_fits(*k, v))
    {
        let mut kind_names: Vec<&str> = kinds.values().map(|k| schedule::holding(*k)).collect();
        kind_names.sort_unstable();
        kind_names.dedup();
        return Err(bad(c, format!("`{name}` holds {}, and `value` must be one: {v}", kind_names.join(" or "))));
    }
    let search_bounds = match p.get("bounds") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let convert = || {
                let [low, high] = v.as_array()?.as_slice() else { return None };
                let (low, high) = (point3(low)?, point3(high)?);
                (0..3).all(|k| low[k] <= high[k]).then_some([low, high])
            };
            Some(convert().ok_or_else(|| bad(c, "bounds must be [[min x, y, z], [max x, y, z]] in internal millimetres with min <= max"))?)
        }
    };
    let rooms = crate::rooms::Rooms::new(m);
    let mut hits: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| cat.as_deref().is_none_or(|k| e.category() == k))
        .filter(|(_, e)| level.is_none_or(|l| m.level_of(e) == Some(l)))
        .filter(|(id, _)| host.is_none_or(|h| m.host_of(*id) == Some(h)))
        .filter(|(_, e)| room.is_none_or(|r| matches!(e, Element::Component(c) if rooms.component(c) == Some(r))))
        .filter(|(id, e)| match &kinds {
            None => true,
            Some((name, kinds)) => kinds.get(e.category()).is_some_and(|kind| {
                let held = match schedule::stored_field(m, e, name) {
                    Some(Value::Null) => None,
                    Some(v) => Some((*kind, v)),
                    None => schedule::field_value_with(m, **id, name, &rooms),
                };
                let empty = held.as_ref().is_none_or(|(_, v)| v.is_null() || v.as_str() == Some(""));
                match &value {
                    None => !empty,
                    Some(wanted) => match &held {
                        Some((_, v)) => holds(*kind, v, wanted),
                        None => wanted.as_str() == Some(""),
                    },
                }
            }),
        })
        .map(|(id, _)| *id)
        .collect();
    let mut without_3d_bounds = 0;
    if let Some([min, max]) = search_bounds {
        let boxes = view3d::bounds_among(m, &hits.iter().copied().collect());
        hits.retain(|id| {
            let Some([lo, hi]) = boxes.get(id) else {
                without_3d_bounds += 1;
                return false;
            };
            (0..3).all(|k| lo[k] <= max[k] && min[k] <= hi[k])
        });
    }
    let page: Vec<Value> = hits.iter().skip(offset).take(limit).map(|id| element_json_with(m, *id, &rooms)).collect();
    let mut result = json!({"count": hits.len(), "returned": page.len(), "elements": page});
    if search_bounds.is_some() {
        result["without_3d_bounds"] = json!(without_3d_bounds);
    }
    Ok(result)
}
