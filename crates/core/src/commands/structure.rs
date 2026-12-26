//! Bars, columns, footings, beams and framing.

use super::*;

pub(super) fn rebar_bars(s: &mut Session, p: &Value) -> R {
    let c = "rebar";
    let mut path = points3(c, p, "points")?;
    if path.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = path.first()
    {
        path.push(first);
    }
    if rebar::length(&path) <= TOL {
        return Err(bad(c, "the bar is too short: its points are all in one place"));
    }
    let diameter = num(c, p, "diameter")?.ok_or_else(|| bad(c, "`diameter` in mm is required"))?;
    let (thin, thick) = rebar::DIAMETERS;
    if !(thin..=thick).contains(&diameter) {
        return Err(bad(c, format!("`diameter` {diameter} mm isn't between {thin} and {thick} mm")));
    }
    let grade = string(c, p, "grade")?.unwrap_or_else(|| rebar::GRADE.into());
    if grade.trim().is_empty() {
        return Err(bad(c, "`grade` can't be blank"));
    }
    let layer = string(c, p, "layer")?.unwrap_or_default();
    let count = count_opt(c, p, "count", 1)?;
    if !(1..=rebar::MAX_BARS).contains(&count) || count.saturating_mul(path.len()) > MAX_POINTS {
        return Err(bad(c, format!("`count` is 1 to {} bars, and the bars' points together up to {MAX_POINTS}", rebar::MAX_BARS)));
    }
    let step = match p.get("step") {
        Some(v) if !v.is_null() => point3(v).ok_or_else(|| bad(c, format!("`step` must be [dx, dy, dz] in mm, got {v}")))?,
        _ if count > 1 => return Err(bad(c, "`step` [dx, dy, dz] is required for more than one bar")),
        _ => [0.0; 3],
    };
    let m = &s.model;
    let host = match id_opt(c, p, "host")? {
        Some(h) => Some(m.elements.id(h).ok_or_else(|| bad(c, format!("no element {h}")))?),
        None => None,
    };
    // Its host's level, unless told another.
    let hosted_at = host.and_then(|h| m.elements.get(h)).and_then(|e| m.level_of(e));
    let level = match hosted_at {
        Some(l) if absent(p.get("level")) => l,
        _ => level_param(c, m, p, "level")?,
    };
    let host = host.map(|h| m.guid(h));
    let m = s.model_mut();
    let ids: Vec<Id> = (0..count)
        .map(|k| {
            let k = k as f64;
            let path = path.iter().map(|q| [q[0] + k * step[0], q[1] + k * step[1], q[2] + k * step[2]]).collect();
            m.insert(Element::Rebar(Rebar { level, host, path, diameter, grade: grade.clone(), layer: layer.clone() }))
        })
        .collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn reinforce_host(s: &mut Session, p: &Value) -> R {
    let c = "reinforce";
    let m = &s.model;
    // A preset's parameters, which what is given with it replaces.
    let preset = string(c, p, "preset")?;
    let merged;
    let (p, kind) = match &preset {
        None => (p, None),
        Some(name) => {
            let pre = m.reinforcement.get(name).ok_or_else(|| bad(c, format!("there's no reinforcement preset `{name}`")))?;
            let mut all = pre.params.clone();
            all.extend(p.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "preset").map(|(k, v)| (k.clone(), v.clone())));
            merged = Value::Object(all);
            (&merged, Some((name, pre.kind.as_str())))
        }
    };
    // One `host`, or a list of `hosts`, each armed alike; each once.
    let hosts: Vec<Id> = match (p.get("host"), p.get("hosts")) {
        (Some(h), Some(l)) if !absent(Some(h)) && !absent(Some(l)) => return Err(bad(c, "give `host` or `hosts`, not both")),
        (v, Some(Value::Array(a))) if absent(v) && (1..=rebar::MAX_HOSTS).contains(&a.len()) => {
            let mut seen = BTreeSet::new();
            a.iter().map(|v| element_id(c, m, v)).collect::<Result<Vec<Id>, String>>()?.into_iter().filter(|id| seen.insert(*id)).collect()
        }
        (v, Some(l)) if absent(v) && !absent(Some(l)) => {
            return Err(bad(c, format!("`hosts` is a list of 1 to {} elements", rebar::MAX_HOSTS)));
        }
        _ => {
            let host = id_opt(c, p, "host")?.ok_or_else(|| bad(c, "`host` (an element) or `hosts` (a list of them) is required"))?;
            vec![m.elements.id(host).ok_or_else(|| bad(c, format!("no element {host}")))?]
        }
    };
    let several = hosts.len() > 1;
    let mut made = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut total = 0;
    for id in &hosts {
        let element = m.elements.get(*id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        let level = m.level_of(element).ok_or_else(|| bad(c, "that element has no level"))?;
        if let Some((name, kind)) = kind.filter(|(_, k)| crate::reinforce::kind_of(element) != Some(*k)) {
            return Err(bad(c, format!("preset `{name}` is for a {kind}, and {id} is a {}", element.category())));
        }
        let crate::reinforce::Made { bars, notes: its } = crate::reinforce::bars(m, element, p)
            .map_err(|e| if several { format!("{e} (for the {} {id})", element.category()) } else { e })?;
        notes.extend(its.into_iter().map(|n| if several { format!("{n} (for the {} {id})", element.category()) } else { n }));
        total += bars.len();
        if total > rebar::MAX_BARS_ALL {
            return Err(bad(
                c,
                format!(
                    "that is more than the {} bars a command makes: arm fewer elements at once, or widen a spacing",
                    rebar::MAX_BARS_ALL
                ),
            ));
        }
        made.push((*id, m.guid(*id), level, bars));
    }
    let hosted: BTreeSet<Guid> = made.iter().map(|(_, g, _, _)| *g).collect();
    // The bars each made before, which this replaces; a bar with no layer was drawn by hand.
    let old: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Rebar(r) if r.host.is_some_and(|h| hosted.contains(&h)) && !r.layer.is_empty()))
        .map(|(i, _)| *i)
        .collect();
    let weight: f64 = made.iter().flat_map(|(_, _, _, bars)| bars).map(|b| rebar::weight_kg(b.diameter, rebar::length(&b.path))).sum();
    let m = s.model_mut();
    for i in &old {
        // A pinned bar the rule made goes as the others do, and its pin with it: the bars in its place are new elements.
        let g = m.guid(*i);
        m.pinned.remove(&g);
        m.elements.remove(*i);
    }
    let mut ids: Vec<Id> = Vec::new();
    for (_, guid, level, bars) in made {
        for b in bars {
            ids.push(m.insert(Element::Rebar(Rebar {
                level,
                host: Some(guid),
                path: b.path,
                diameter: b.diameter,
                grade: b.grade,
                layer: b.layer.into(),
            })));
        }
    }
    notes.truncate(rebar::MAX_NOTES);
    Ok(
        json!({"ids": ids, "count": ids.len(), "hosts": hosts.len(), "removed": old.len(), "weight_kg": (weight * 1000.0).round() / 1000.0, "notes": notes}),
    )
}

pub(super) fn reinforcement_preset(s: &mut Session, p: &Value) -> R {
    let c = "reinforcement_preset";
    only(c, p, &["name", "kind", "params", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"presets": s.model.reinforcement}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.reinforcement.remove(&name).is_none() {
            return Err(bad(c, format!("there's no reinforcement preset `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.reinforcement.get(&name).cloned();
    let kind = string(c, p, "kind")?
        .or_else(|| was.as_ref().map(|w| w.kind.clone()))
        .ok_or_else(|| bad(c, format!("`kind` ({}) is required for a new preset", crate::reinforce::KINDS.join(", "))))?;
    let params = match p.get("params") {
        Some(Value::Object(o)) => o.clone(),
        None | Some(Value::Null) => was.map(|w| w.params).ok_or_else(|| bad(c, "`params` {…} is required for a new preset"))?,
        Some(v) => return Err(bad(c, format!("`params` must be an object of reinforce's parameters, got {v}"))),
    };
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.reinforcement.contains_key(&to) {
                return Err(bad(c, format!("there's already a reinforcement preset `{to}`")));
            }
            m.reinforcement.remove(&name);
            rename_entry(m, &LibKind::ReinforcementPreset, &name, &to);
            to
        }
        _ => name,
    };
    let preset = crate::reinforce::Preset { kind, params };
    preset.check(&name).map_err(|e| bad(c, e))?;
    if !m.reinforcement.contains_key(&name) && m.reinforcement.len() >= crate::reinforce::MAX_PRESETS {
        return Err(bad(c, format!("the project holds up to {} presets", crate::reinforce::MAX_PRESETS)));
    }
    m.reinforcement.insert(name.clone(), preset.clone());
    Ok(json!({"name": name, "preset": preset}))
}

/// The top of something standing on `level`: up to the next level, or `height` mm tall, or up to
/// `top_level`; and that height.
pub(super) fn top_param(c: &str, m: &Model, p: &Value, level: impl Key) -> Result<(Option<Guid>, f64), String> {
    let height = num(c, p, "height")?;
    let top_level = match p.get("top_level") {
        v if absent(v) => height.is_none().then(|| m.level_above(level)).flatten(),
        _ => Some(level_param(c, m, p, "top_level")?),
    };
    Ok((top_level, height.unwrap_or(DEFAULT_HEIGHT)))
}

pub(super) fn column(s: &mut Session, p: &Value) -> R {
    let e = stood_of(&s.model, p, "column")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

pub(super) fn structural_column(s: &mut Session, p: &Value) -> R {
    from_catalogue(s, p, "structuralcolumn");
    let e = stood_of(&s.model, p, "structuralcolumn")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

pub(super) fn footing(s: &mut Session, p: &Value) -> R {
    let e = stood_of(&s.model, p, "footing")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

/// The column, structural column or footing (`category`) that `p` asks for, as its command makes it, not yet in the model:
/// a tool previews what a click would make.
pub fn stood_of(m: &Model, p: &Value, category: &str) -> Result<Element, String> {
    let c = command_of(category);
    let at = point_req(c, p, "at")?;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, category)?;
    let angle = num(c, p, "angle")?.unwrap_or(0.0);
    // An isolated footing is a column laid flat: as thick as `thickness`, its top `offset` over the level.
    if category == "footing" {
        let thickness = num(c, p, "thickness")?.unwrap_or(400.0);
        if thickness <= 0.0 {
            return Err(bad(c, format!("`thickness` must be above zero, got {thickness}")));
        }
        let top = num(c, p, "offset")?.unwrap_or(0.0);
        let col = Column {
            imported: None,
            params: Default::default(),
            type_name,
            level,
            at,
            angle,
            top_level: None,
            height: thickness,
            base_offset: top - thickness,
            top_offset: 0.0,
            attach_top: None,
            attach_base: None,
            room_bounding: true,
        };
        return Ok(Element::Footing(col));
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let col = Column {
        imported: None,
        room_bounding: true,
        params: Default::default(),
        type_name,
        level,
        at,
        angle,
        top_level,
        height,
        base_offset: num(c, p, "base_offset")?.unwrap_or(0.0),
        top_offset: num(c, p, "top_offset")?.unwrap_or(0.0),
        attach_top: id_opt(c, p, "attach_top")?,
        attach_base: id_opt(c, p, "attach_base")?,
    };
    Ok(if category == "column" { Element::Column(col) } else { Element::StructuralColumn(col) })
}

pub(super) fn beam(s: &mut Session, p: &Value) -> R {
    chain(s, p, "beam")
}

pub(super) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A framing member's width and depth axes, where a spec gives none: its depth up (or, for a vertical member, along y) and its
/// width square to both.
pub(super) fn framing_axes(axis: [f64; 3]) -> Result<([f64; 3], [f64; 3]), String> {
    let Some((a, _)) = unit3(axis) else { return Err("its start and end are in one place".into()) };
    let up = [0.0, 0.0, 1.0];
    let d = if dot3(a, up).abs() > 1.0 - 1e-6 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let depth = {
        let v = [d[0] - a[0] * dot3(a, d), d[1] - a[1] * dot3(a, d), d[2] - a[2] * dot3(a, d)];
        unit3(v).map(|(u, _)| u).ok_or("its axis has no depth direction")?
    };
    let width = cross3(depth, a);
    let (width, _) = unit3(width).ok_or("its axis has no width direction")?;
    Ok((width, depth))
}

/// `key` as three lengths in mm.
pub(super) fn vec3(c: &str, p: &Value, key: &str) -> Result<[f64; 3], String> {
    let v = p.get(key).ok_or_else(|| bad(c, format!("`{key}` is required")))?;
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(c, format!("`{key}` is [x, y, z] in mm, got {v}")))?;
    let mut out = [0.0; 3];
    for (i, x) in a.iter().enumerate() {
        out[i] = x
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .ok_or_else(|| bad(c, format!("`{key}` is [x, y, z] in mm, got {v}")))?;
    }
    Ok(out)
}

/// `key` as three lengths in mm, if given.
pub(super) fn vec3_opt(c: &str, p: &Value, key: &str) -> Result<Option<[f64; 3]>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        _ => vec3(c, p, key).map(Some),
    }
}

/// `key` as two points in plan, if given; `null` says none.
pub(super) fn path_param(c: &str, p: &Value, key: &str) -> Result<Option<[P2; 2]>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Array(a)) if a.len() == 2 => match (point(&a[0]), point(&a[1])) {
            (Some(x), Some(y)) => Ok(Some([x, y])),
            _ => Err(bad(c, format!("`{key}` is [[x, y], [x, y]] in mm"))),
        },
        Some(v) => Err(bad(c, format!("`{key}` is [[x, y], [x, y]] in mm, got {v}"))),
        None => Ok(None),
    }
}

/// The framing system `key` names, by id, GUID or name, if given.
pub(super) fn framing_system_of(c: &str, m: &Model, p: &Value, key: &str) -> Result<Option<Id>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::String(n)) if Guid::parse(n).is_none() => m
            .elements
            .iter()
            .find(|(_, e)| matches!(e, Element::FramingSystem(s) if s.name == *n))
            .map(|(id, _)| *id)
            .map(Some)
            .ok_or_else(|| bad(c, format!("there's no framing system named `{n}`"))),
        Some(v) => element_id(c, m, v).map(Some),
        None => Ok(None),
    }
}

/// A framing system's members, in id order, as the system's `members` says.
pub(super) fn framing_system_members(m: &Model, system: Guid) -> Vec<Id> {
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::FramingMember(mb) if mb.system == Some(system) => Some(*id),
            _ => None,
        })
        .collect()
}

/// A framing member's spec, read as `framing_members` gives it.
pub(super) fn framing_member_spec(c: &str, spec: &Value, host: Option<Guid>, system: Option<Guid>) -> Result<FramingMember, String> {
    let key = spec
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|k| !k.is_empty() && k.chars().count() <= 128)
        .ok_or_else(|| bad(c, "each member needs a `key` of 1 to 128 characters"))?
        .to_string();
    let role = spec.get("role").and_then(Value::as_str).and_then(crate::framing::Role::parse).ok_or_else(|| {
        let roles: Vec<&str> = crate::framing::Role::ALL.iter().map(|r| r.name()).collect();
        bad(c, format!("`{key}`: `role` is one of {}", roles.join(", ")))
    })?;
    let start = vec3(c, spec, "start").map_err(|e| format!("{key}: {e}"))?;
    let end = vec3(c, spec, "end").map_err(|e| format!("{key}: {e}"))?;
    let Some((axis, _length)) = unit3([end[0] - start[0], end[1] - start[1], end[2] - start[2]]) else {
        return Err(bad(c, format!("`{key}`: its start and end are in one place")));
    };
    let width = spec
        .get("width")
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite() && *x > 0.0)
        .ok_or_else(|| bad(c, format!("`{key}`: `width` is a length above zero, in mm")))?;
    let depth = spec
        .get("depth")
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite() && *x > 0.0)
        .ok_or_else(|| bad(c, format!("`{key}`: `depth` is a length above zero, in mm")))?;
    let plies = match spec.get("plies") {
        v if absent(v) => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=8).contains(n))
            .ok_or_else(|| bad(c, format!("`{key}`: `plies` is a whole number from 1 to 8, got {v}")))?,
        None => 1,
    };
    let plies_axis = match spec.get("plies_axis") {
        v if absent(v) => PliesAxis::Width,
        Some(Value::String(s)) if s.eq_ignore_ascii_case("width") => PliesAxis::Width,
        Some(Value::String(s)) if s.eq_ignore_ascii_case("depth") => PliesAxis::Depth,
        Some(v) => return Err(bad(c, format!("`{key}`: `plies_axis` is `width` or `depth`, got {v}"))),
        None => PliesAxis::Width,
    };
    let (default_width, default_depth) = framing_axes(axis).map_err(|e| bad(c, format!("`{key}`: {e}")))?;
    let normalize = |what: &str, v: [f64; 3]| -> Result<[f64; 3], String> {
        unit3(v).map(|(u, _)| u).ok_or_else(|| bad(c, format!("`{key}`: `{what}` is a direction, not a zero vector")))
    };
    let width_axis = match vec3_opt(c, spec, "width_axis").map_err(|e| format!("{key}: {e}"))? {
        Some(v) => normalize("width_axis", v)?,
        None => default_width,
    };
    let depth_axis = match vec3_opt(c, spec, "depth_axis").map_err(|e| format!("{key}: {e}"))? {
        Some(v) => normalize("depth_axis", v)?,
        None => default_depth,
    };
    let material = spec.get("material").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let density = match spec.get("density") {
        v if absent(v) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or_else(|| bad(c, format!("`{key}`: `density` is kg/m³ at or above zero, got {v}")))?,
        ),
        None => None,
    };
    let params = match spec.get("params") {
        v if absent(v) => BTreeMap::new(),
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(v) => return Err(bad(c, format!("`{key}`: `params` is an object of parameter values, got {v}"))),
        None => BTreeMap::new(),
    };
    if width_axis.iter().chain(depth_axis.iter()).any(|x| !x.is_finite())
        || (dot3(width_axis, depth_axis).abs() > 1e-6)
        || dot3(width_axis, axis).abs() > 1e-6
        || dot3(depth_axis, axis).abs() > 1e-6
    {
        return Err(bad(c, format!("`{key}`: `width_axis` and `depth_axis` must be square to its axis and to each other")));
    }
    Ok(FramingMember {
        key,
        role,
        host,
        system,
        start,
        end,
        width,
        depth,
        plies,
        plies_axis,
        width_axis,
        depth_axis,
        material,
        density,
        params,
    })
}

pub(super) fn framing_system(s: &mut Session, p: &Value) -> R {
    let c = "framing_system";
    let generate = flag(c, p, "generate")?;
    let m = &s.model;
    let given_name = string(c, p, "name")?;
    let id = match framing_system_of(c, m, p, "id")? {
        Some(id) => Some(id),
        None => given_name
            .as_deref()
            .and_then(|n| m.elements.iter().find(|(_, e)| matches!(e, Element::FramingSystem(s) if s.name == n)).map(|(id, _)| *id)),
    };
    let (id, mut sys) = match id {
        Some(id) => match m.elements.get(id) {
            Some(Element::FramingSystem(sys)) => (Some(id), sys.clone()),
            Some(other) => return Err(bad(c, format!("{id} is a {}, not a framing system", other.category()))),
            None => return Err(bad(c, format!("no element {id}"))),
        },
        None => (
            None,
            FramingSystem {
                name: String::new(),
                type_name: String::new(),
                host: None,
                path: None,
                at: None,
                envelope: None,
                outline: None,
                holes: Vec::new(),
                kind: SystemKind::Manual,
                rule: FramingRule::default(),
                members: Vec::new(),
            },
        ),
    };
    if let Some(type_name) = string(c, p, "type")? {
        let Some(t) = m.types.framing_system.get(&type_name) else {
            let there: Vec<&str> = m.types.framing_system.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no Framing System type `{type_name}` (there are: {})", there.join(", "))));
        };
        if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
            return Err(bad(c, format!("the Framing System type `{type_name}` has no Framing Rule; edit it and choose one first")));
        }
        sys.type_name = type_name;
        // Its kind is the instance's own: a type carries no settings beside its Framing Rule.
        sys.rule = t.rule(m);
    }
    if let Some(name) = given_name {
        if name.chars().count() > MAX_TEXT {
            return Err(bad(c, format!("`name` is longer than {MAX_TEXT} characters")));
        }
        sys.name = name;
    } else if id.is_none() {
        // A system with no name still needs one to be found by.
        sys.name = "Framing System".to_string();
    }
    if let Some(kind) = string(c, p, "kind")? {
        sys.kind = SystemKind::parse(&kind).ok_or_else(|| {
            let names: Vec<&str> = SystemKind::ALL.iter().map(|k| k.name()).collect();
            bad(c, format!("`kind` is one of {}, got `{kind}`", names.join(", ")))
        })?;
    } else if id.is_none() {
        return Err(bad(c, "`kind` is required when a system is made: wall, joists, rafters or manual"));
    }
    if let Some(v) = p.get("host") {
        if v.is_null() {
            sys.host = None;
        } else {
            sys.host = Some(m.guid(element_id(c, m, v)?));
        }
    }
    if let Some(v) = p.get("path") {
        sys.path = if v.is_null() { None } else { path_param(c, p, "path")? };
    }
    if p.get("at").is_some() {
        sys.at = point_opt(c, p, "at")?.map(|q| [q.0, q.1]);
    }
    if let Some(v) = p.get("envelope").filter(|v| !v.is_null()) {
        sys.envelope = Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`envelope`: {e}")))?);
    }
    if p.get("outline").is_some() {
        sys.outline = match p.get("outline") {
            Some(Value::Null) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`outline`: {e}")))?),
            None => None,
        };
        if sys.outline.is_none() && p.get("holes").is_none() {
            sys.holes.clear();
        }
    }
    if p.get("holes").is_some() {
        sys.holes = rings(c, p, "holes")?.unwrap_or_default();
    }
    if sys.host.is_some() && sys.path.is_some() {
        return Err(bad(c, "`host` and `path` are never both given"));
    }
    if let Some(v) = p.get("rule").filter(|v| !v.is_null()) {
        sys.rule = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`rule`: {e}")))?;
    }
    // Listed members are joined to it; those not listed are let go, as the recomputed list below says.
    let listed: Option<Vec<Id>> = match p.get("members").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::Array(a)) if a.len() <= 5000 => Some(a.iter().map(|v| element_id(c, m, v)).collect::<Result<Vec<_>, _>>()?),
        Some(Value::Array(_)) => return Err(bad(c, "`members` lists more than 5000 members")),
        Some(v) => return Err(bad(c, format!("`members` is a list of members, not {v}"))),
    };
    if let Some(ids) = &listed {
        let mut seen = BTreeSet::new();
        for id in ids {
            if !seen.insert(*id) {
                return Err(bad(c, format!("`members` names {id} twice")));
            }
            if !matches!(m.elements.get(*id), Some(Element::FramingMember(_))) {
                return Err(bad(c, format!("{id} is not a framing member")));
            }
        }
    }
    let m = s.model_mut();
    let id = match id {
        Some(id) => {
            m.elements.insert(id, Element::FramingSystem(sys.clone()));
            id
        }
        None => m.insert(Element::FramingSystem(sys.clone())),
    };
    let system_guid = m.guid(id);
    if let Some(ids) = listed {
        for member in m
            .elements
            .iter()
            .filter_map(|(mid, e)| match e {
                Element::FramingMember(mb) if mb.system == Some(system_guid) && !ids.contains(mid) => Some(*mid),
                _ => None,
            })
            .collect::<Vec<_>>()
        {
            if let Some(Element::FramingMember(mb)) = m.elements.get_mut(member) {
                mb.system = None;
            }
        }
        for member in ids {
            let member_guid = m.guid(member);
            let old = match m.elements.get(member) {
                Some(Element::FramingMember(mb)) => mb.system,
                _ => None,
            };
            // Leaving another system's list, if it was in one.
            if let Some(old) = old.filter(|old| *old != system_guid)
                && let Some(old_id) = m.elements.id(old)
                && let Some(Element::FramingSystem(os)) = m.elements.get_mut(old_id)
            {
                os.members.retain(|g| *g != member_guid);
            }
            if let Some(Element::FramingMember(mb)) = m.elements.get_mut(member) {
                mb.system = Some(system_guid);
                if mb.host.is_none() {
                    mb.host = sys.host;
                }
            }
        }
    }
    let members = framing_system_members(m, system_guid);
    let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
    if let Some(Element::FramingSystem(written)) = m.elements.get_mut(id) {
        written.members = guids;
    }
    // Its rule and contour made into real members: the ones it had that the rule no longer makes go. A contour change made
    // by its grips or its sketch moves them too, without a `generate`: they follow the outline that was just drawn.
    let contour = p.get("envelope").is_some_and(|v| !v.is_null()) || p.get("outline").is_some() || p.get("holes").is_some();
    let generated = regenerate_auto(s, id, generate || contour);
    let m = &s.model;
    let sys = match m.elements.get(id) {
        Some(Element::FramingSystem(sys)) => sys,
        _ => return Err(bad(c, "the framing system went missing")),
    };
    let mut out = json!({
        "id": id, "guid": m.guid(id), "name": sys.name, "type": sys.type_name, "kind": sys.kind.name(), "host": sys.host,
        "path": sys.path, "at": sys.at, "envelope": sys.envelope, "outline": sys.outline, "holes": sys.holes, "rule": sys.rule, "members": sys.members
    });
    if let Some(generated) = generated {
        out["generated"] = generated;
    }
    Ok(out)
}

/// A system's own (`auto/…`) members remade from its current contour and rule: `Some` with what was made, kept and removed,
/// or `None` when it has none and none were forced. Members placed by hand (`manual/…`) are never touched.
pub(super) fn regenerate_auto(s: &mut Session, system: Id, force: bool) -> Option<Value> {
    let guid = s.model.guid(system);
    let has_auto = s
        .model
        .elements
        .iter()
        .any(|(_, e)| matches!(e, Element::FramingMember(mb) if mb.system == Some(guid) && mb.key.starts_with("auto/")));
    if !force && !has_auto {
        return None;
    }
    let (specs, warnings) = match s.model.elements.get(system) {
        Some(Element::FramingSystem(sys)) => auto_members(&s.model, sys, guid),
        _ => (Vec::new(), vec!["the framing system went missing".to_string()]),
    };
    let (created, updated, removed) = apply_auto_members(s.model_mut(), system, specs);
    Some(json!({"created": created, "updated": updated, "removed": removed, "warnings": warnings}))
}

/// The members a system's kind, contour and rule lay, and what couldn't be laid: its host's computed framing where it has one
/// (a wall's studs and plates, a floor's joists, a roof's rafters), else a grid across its contour.
pub(super) fn auto_members(m: &Model, sys: &FramingSystem, system: Guid) -> (Vec<FramingMember>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut out = Vec::new();
    let role = match sys.kind {
        SystemKind::Wall => crate::framing::Role::Stud,
        SystemKind::Rafters => crate::framing::Role::Rafter,
        SystemKind::Joists | SystemKind::Manual => crate::framing::Role::Joist,
    };
    // A host that is framed already has exact members: its own framing type knows the openings, plates and headers.
    if sys.kind != SystemKind::Manual
        && let Some(host) = sys.host.and_then(|g| m.elements.id(g))
    {
        match crate::framing::of(m, host) {
            Ok(Some(f)) => {
                for mb in &f.members {
                    if let Some(spec) = auto_from_member(m, sys, &f, mb, system) {
                        out.push(spec);
                    }
                }
                if out.is_empty() {
                    warnings.push("its host is framed but laid no members".to_string());
                }
                return (out, warnings);
            }
            // Its host isn't framed: the grid below lays it from the system's own contour and rule.
            Ok(None) => {}
            Err(e) => warnings.push(e),
        }
    }
    let Some((poly, holes)) = auto_contour(m, sys) else {
        warnings.push("it has no contour: drag its grips, edit its boundary, or give it a host".to_string());
        return (out, warnings);
    };
    if poly.len() < 3 {
        warnings.push("its contour has fewer than three points".to_string());
        return (out, warnings);
    }
    let (width, depth, plies, plies_axis, material, density, spacing) = auto_section(m, sys, role);
    if !(spacing.is_finite() && spacing > 0.0) {
        warnings.push("its spacing is not a length above zero".to_string());
        return (out, warnings);
    }
    let z_top = auto_z_top(sys, depth);
    let along_x = sys.rule.direction.as_deref() != Some("y");
    let (lo, hi) = poly.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        let v = if along_x { p.1 } else { p.0 };
        (lo.min(v), hi.max(v))
    });
    if !(lo.is_finite() && hi.is_finite()) {
        warnings.push("its contour has no finite extent".to_string());
        return (out, warnings);
    }
    // At least the first and last members, wherever the contour is and however its spacing falls: they sit half a member
    // inside its edges, and the grid between them is every `spacing`. A contour narrower than one member gets one in its middle.
    let inset = (width / 2.0).min((hi - lo) / 2.0);
    // The rule's Offset sets the first and last members back from the contour's edges, over the half a section they keep.
    let set_back = sys.rule.offset.unwrap_or(0.0).max(0.0);
    let middle = (lo + hi) / 2.0;
    let (first_station, last_station) = ((lo + inset + set_back).min(middle), (hi - inset - set_back).max(middle));
    let mut stations = vec![first_station];
    if last_station - first_station > 0.01 {
        let between = ((last_station - first_station) / spacing).floor().max(0.0) as usize;
        for k in 1..=between {
            let station = first_station + k as f64 * spacing;
            if station < last_station - 0.01 {
                stations.push(station);
            }
        }
        stations.push(last_station);
    }
    stations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut count = 0usize;
    for station in stations {
        for (seg, (a, b)) in auto_spans(&poly, &holes, along_x, station).into_iter().enumerate() {
            if b - a < 1.0 {
                continue;
            }
            let key = format!("auto/{}/{station:.1}/{seg}", if along_x { "x" } else { "y" });
            let (start, end) = if along_x {
                ([a, station, z_top - depth / 2.0], [b, station, z_top - depth / 2.0])
            } else {
                ([station, a, z_top - depth / 2.0], [station, b, z_top - depth / 2.0])
            };
            let Some((width_axis, depth_axis)) = framing_axes([end[0] - start[0], end[1] - start[1], end[2] - start[2]]).ok() else {
                continue;
            };
            out.push(FramingMember {
                key,
                role,
                host: sys.host,
                system: Some(system),
                start,
                end,
                width,
                depth,
                plies,
                plies_axis,
                width_axis,
                depth_axis,
                material: material.clone(),
                density,
                params: BTreeMap::new(),
            });
            count += 1;
            if count >= 5000 {
                warnings.push("its contour needs more than 5000 members: use a wider spacing".to_string());
                return (out, warnings);
            }
        }
    }
    if out.is_empty() {
        warnings.push("its contour left no room for a member".to_string());
    }
    (out, warnings)
}

/// A computed framing member as a `FramingMember`, in its host's or its slope's frame.
pub(super) fn auto_from_member(
    m: &Model,
    sys: &FramingSystem,
    f: &crate::framing::Framing,
    mb: &crate::framing::Member,
    system: Guid,
) -> Option<FramingMember> {
    use crate::framing::Grain;
    let [origin, x] = f.frame_of(mb);
    let perp = x.perp();
    let at = |s: f64, a: f64| origin + x * s + perp * a;
    let (start, end) = match mb.grain {
        Grain::Up => {
            let p = at((mb.s[0] + mb.s[1]) / 2.0, (mb.across[0] + mb.across[1]) / 2.0);
            ([p.0, p.1, mb.bottom[0]], [p.0, p.1, mb.top[0]])
        }
        Grain::Along => {
            let a = (mb.across[0] + mb.across[1]) / 2.0;
            let (p, q) = (at(mb.s[0], a), at(mb.s[1], a));
            ([p.0, p.1, (mb.bottom[0] + mb.top[0]) / 2.0], [q.0, q.1, (mb.bottom[1] + mb.top[1]) / 2.0])
        }
        Grain::Across => {
            let s = (mb.s[0] + mb.s[1]) / 2.0;
            let (p, q) = (at(s, mb.across[0]), at(s, mb.across[1]));
            let z = (mb.bottom[0] + mb.top[0]) / 2.0;
            ([p.0, p.1, z], [q.0, q.1, z])
        }
    };
    let (width_axis, depth_axis) = framing_axes([end[0] - start[0], end[1] - start[1], end[2] - start[2]]).ok()?;
    let (mut width, mut depth, mut plies, mut plies_axis) = (mb.section[0], mb.section[1], mb.plies, PliesAxis::Width);
    let mut material = f.material.clone();
    let mut density = None;
    if let Some(section) = f_section(m, sys, mb.role) {
        width = section.width;
        depth = section.depth;
        plies = section.plies;
        plies_axis = section.plies_axis;
        if !section.material.is_empty() {
            material = section.material.clone();
        }
        density = section.density;
    }
    if let Some(w) = sys.rule.thickness {
        width = w;
    }
    if let Some(d) = sys.rule.depth {
        depth = d;
    }
    if let Some(m) = &sys.rule.material
        && !m.is_empty()
    {
        material = m.clone();
    }
    if let Some(d) = sys.rule.density {
        density = Some(d);
    }
    Some(FramingMember {
        key: format!("auto/{}", mb.key),
        role: mb.role,
        host: sys.host,
        system: Some(system),
        start,
        end,
        width,
        depth,
        plies,
        plies_axis,
        width_axis,
        depth_axis,
        material,
        density,
        params: BTreeMap::new(),
    })
}

/// A Framing System type's section for `role`, if the system names one.
pub(super) fn f_section<'a>(m: &'a Model, sys: &FramingSystem, role: crate::framing::Role) -> Option<&'a MemberSection> {
    m.types.framing.get(sys.rule.framing_type.as_deref()?)?.sections.get(role.name())
}

/// A system's contour in plan: its `outline`, else its `envelope`, else its host's outline, with the holes no member is laid in.
pub(super) fn auto_contour(m: &Model, sys: &FramingSystem) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    // The box its grips gave it wins, as it does in a plan; Edit Boundary clears it, leaving `outline`.
    if let Some([lo, hi]) = sys.envelope {
        return Some((vec![P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])], Vec::new()));
    }
    if let Some(outline) = &sys.outline
        && outline.len() >= 3
    {
        return Some((outline.clone(), sys.holes.clone()));
    }
    let host = sys.host.and_then(|g| m.elements.id(g))?;
    match m.elements.get(host) {
        Some(Element::Wall(_)) => Some((walls::outline_in(m, host, None), Vec::new())),
        Some(Element::Floor(f)) => Some((f.boundary.clone(), f.openings.clone())),
        Some(Element::Roof(r)) => Some((m.roof_outline(r), r.courtyards.iter().chain(&r.openings).cloned().collect())),
        Some(Element::Ceiling(c)) => Some((c.boundary.clone(), c.openings.clone())),
        _ => None,
    }
}

/// The width, depth, plies, the way they lie, material, density and spacing a system's rule and type give its members.
pub(super) fn auto_section(
    m: &Model,
    sys: &FramingSystem,
    role: crate::framing::Role,
) -> (f64, f64, u32, PliesAxis, String, Option<f64>, f64) {
    // The Framing Rule is the source of the sizes; a rule's own fields only fill in where a system names no rule.
    let ft = sys.rule.framing_type.as_deref().and_then(|n| m.types.framing.get(n));
    let mut width = ft.map(|t| t.thickness).or(sys.rule.thickness);
    let mut depth = sys.rule.depth;
    let mut plies = 1;
    let mut plies_axis = PliesAxis::Width;
    let mut material = ft.and_then(|t| t.material.clone()).or_else(|| sys.rule.material.clone()).unwrap_or_default();
    let mut density = sys.rule.density;
    if let Some(section) = ft.and_then(|t| t.sections.get(role.name())) {
        width = Some(section.width);
        depth = Some(section.depth);
        plies = section.plies;
        plies_axis = section.plies_axis;
        if material.is_empty() {
            material = section.material.clone();
        }
        if density.is_none() {
            density = section.density;
        }
    }
    if let Some(ft) = ft {
        if width.is_none() {
            width = Some(ft.thickness);
        }
        if material.is_empty() {
            material = ft.material.clone().unwrap_or_default();
        }
    }
    let spacing = ft.map(|t| t.spacing).or(sys.rule.spacing).unwrap_or(406.4);
    (width.unwrap_or(38.0), depth.unwrap_or(89.0), plies, plies_axis, material, density, spacing)
}

/// The top of a system's plane: its `envelope`'s top, else its members sit on the level (bottom at 0).
pub(super) fn auto_z_top(sys: &FramingSystem, depth: f64) -> f64 {
    match sys.envelope {
        Some([_, hi]) if hi[2] > 0.0 => hi[2],
        _ => depth,
    }
}

/// The stretches of `poly` a line crosses, less those inside any of `holes`: `(from, to)` in the line's own coordinate,
/// paired across the polygon so a concave contour leaves its gaps, and split where a hole cuts them.
pub(super) fn auto_spans(poly: &[P2], holes: &[Vec<P2>], along_x: bool, c: f64) -> Vec<(f64, f64)> {
    let coord = |p: &P2| if along_x { p.1 } else { p.0 };
    let run = |p: &P2| if along_x { p.0 } else { p.1 };
    let crossings = |ring: &[P2]| {
        let mut hits: Vec<f64> = Vec::new();
        for i in 0..ring.len() {
            let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
            let (a, b) = (coord(&p), coord(&q));
            if (a <= c) == (b <= c) || (a - b).abs() < 1e-9 {
                continue;
            }
            let t = (c - a) / (b - a);
            hits.push(run(&p) + t * (run(&q) - run(&p)));
        }
        hits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        hits.iter().step_by(2).zip(hits.iter().skip(1).step_by(2)).map(|(&a, &b)| (a, b)).filter(|(a, b)| b > a).collect::<Vec<_>>()
    };
    let mut spans = crossings(poly);
    for hole in holes {
        for (a, b) in crossings(hole) {
            spans = spans
                .into_iter()
                .flat_map(|(s, e)| {
                    if b <= s || a >= e {
                        vec![(s, e)]
                    } else {
                        let mut left = Vec::with_capacity(2);
                        if s < a {
                            left.push((s, a.min(e)));
                        }
                        if b < e {
                            left.push((b.max(s), e));
                        }
                        left
                    }
                })
                .filter(|(s, e)| e - s > 1e-9)
                .collect();
        }
    }
    spans
}

/// Makes `specs` the system's auto members: those by key updated, new ones made, its old auto members the specs no longer
/// name removed. Manual members are left alone.
pub(super) fn apply_auto_members(m: &mut Model, system: Id, specs: Vec<FramingMember>) -> (usize, usize, usize) {
    let guid = m.guid(system);
    let mut existing: BTreeMap<String, Id> = BTreeMap::new();
    for (id, e) in m.elements.iter() {
        if let Element::FramingMember(mb) = e
            && mb.system == Some(guid)
            && mb.key.starts_with("auto/")
        {
            existing.insert(mb.key.clone(), *id);
        }
    }
    let keys: BTreeSet<String> = specs.iter().map(|s| s.key.clone()).collect();
    let (mut created, mut updated) = (0usize, 0usize);
    for spec in specs {
        match existing.get(&spec.key).copied() {
            Some(id) => {
                m.elements.insert(id, Element::FramingMember(spec));
                updated += 1;
            }
            None => {
                m.insert(Element::FramingMember(spec));
                created += 1;
            }
        }
    }
    let mut removed = 0usize;
    for (key, id) in existing {
        if !keys.contains(&key) {
            let guid = m.guid(id);
            m.pinned.remove(&guid);
            m.elements.remove(id);
            removed += 1;
        }
    }
    let members = framing_system_members(m, guid);
    let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
    if let Some(Element::FramingSystem(written)) = m.elements.get_mut(system) {
        written.members = guids;
    }
    (created, updated, removed)
}

pub(super) fn framing_members(s: &mut Session, p: &Value) -> R {
    let c = "framing_members";
    let m = &s.model;
    let system = framing_system_of(c, m, p, "system")?;
    let system_guid = match system {
        Some(id) => match m.elements.get(id) {
            Some(Element::FramingSystem(s)) => Some((m.guid(id), s.host)),
            _ => None,
        },
        None => None,
    };
    if system.is_some() && system_guid.is_none() {
        return Err(bad(c, "`system` must name a framing system"));
    }
    let host = match p.get("host").filter(|v| !v.is_null()) {
        Some(v) => Some(m.guid(element_id(c, m, v)?)),
        None => system_guid.and_then(|(_, h)| h),
    };
    let host = host.and_then(|g| m.elements.id(g));
    if let Some(h) = host
        && !matches!(m.elements.get(h), Some(Element::Wall(_) | Element::Floor(_) | Element::Roof(_)))
    {
        return Err(bad(c, format!("`host` must be a wall, a floor or a roof, and {h} is not")));
    }
    let prune = flag(c, p, "prune")?;
    if prune && system.is_none() {
        return Err(bad(c, "`prune` needs a `system`: a package of manual members is never removed"));
    }
    let specs = p.get("members").and_then(Value::as_array).ok_or_else(|| bad(c, "`members` is required: a list of member specs"))?;
    if specs.len() > 5000 {
        return Err(bad(c, format!("`members` lists {} members; up to 5000 in one call", specs.len())));
    }
    // The members in its scope: its system's, or the manual group of its host.
    let mut existing: BTreeMap<String, Id> = BTreeMap::new();
    for (id, e) in m.elements.iter() {
        if let Element::FramingMember(mb) = e {
            let inside = match system {
                Some(sys) => mb.system == Some(m.guid(sys)),
                None => mb.system.is_none() && mb.host == host.map(|h| m.guid(h)),
            };
            if inside && existing.insert(mb.key.clone(), *id).is_some() {
                return Err(bad(c, format!("two of its members have the key `{}`; rename one with `modify`", mb.key)));
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut made = Vec::new();
    for spec in specs {
        let mut member = framing_member_spec(c, spec, host.map(|h| m.guid(h)), system.map(|sys| m.guid(sys)))?;
        if !seen.insert(member.key.clone()) {
            return Err(bad(c, format!("`{}` is in the list twice", member.key)));
        }
        // A field its spec leaves out keeps what the member had, so an update of its geometry alone loses neither its plies,
        // its material, its density, its parameters nor the way its plies lie.
        if let Some(Element::FramingMember(old)) = existing.get(&member.key).and_then(|id| m.elements.get(*id)) {
            let absent = |key: &str| spec.get(key).is_none_or(Value::is_null);
            if absent("plies") {
                member.plies = old.plies;
            }
            if absent("plies_axis") {
                member.plies_axis = old.plies_axis;
            }
            if absent("material") {
                member.material = old.material.clone();
            }
            if absent("density") {
                member.density = old.density;
            }
            if absent("params") {
                member.params = old.params.clone();
            }
        }
        made.push(member);
    }
    let removed_keys: Vec<String> = if prune { existing.keys().filter(|k| !seen.contains(*k)).cloned().collect() } else { Vec::new() };
    // What is pinned is refused before anything changes.
    for key in &removed_keys {
        if let Some(id) = existing.get(key)
            && m.pinned.contains(&m.guid(*id))
        {
            return Err(bad(c, format!("the member `{key}` is pinned; unpin it before pruning it")));
        }
    }
    let m = s.model_mut();
    let (mut created, mut updated) = (0usize, 0usize);
    let mut result = Vec::new();
    for member in made {
        let id = match existing.get(&member.key).copied() {
            Some(id) => {
                m.elements.insert(id, Element::FramingMember(member.clone()));
                updated += 1;
                id
            }
            None => {
                created += 1;
                m.insert(Element::FramingMember(member.clone()))
            }
        };
        result.push(json!({"key": member.key, "id": id, "guid": m.guid(id)}));
    }
    let mut removed = 0usize;
    for key in removed_keys {
        if let Some(id) = existing.get(&key) {
            let guid = m.guid(*id);
            m.pinned.remove(&guid);
            m.elements.remove(id);
            removed += 1;
        }
    }
    if let Some(sys) = system {
        let members = framing_system_members(m, m.guid(sys));
        let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
        if let Some(Element::FramingSystem(written)) = m.elements.get_mut(sys) {
            written.members = guids;
        }
    }
    Ok(json!({
        "system": system, "created": created, "updated": updated, "removed": removed, "members": result
    }))
}

pub(super) fn strip_footing(s: &mut Session, p: &Value) -> R {
    chain(s, p, "stripfooting")
}
