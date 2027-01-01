//! Renaming, a type deleted, and purge.

use super::*;

/// A library selector can use a stable object ID, a project key or a display name.
pub(crate) fn selected_object(c: &str, m: &Model, p: &Value) -> Result<Option<String>, String> {
    let Some(name) = string(c, p, "object")? else {
        if !absent(p.get("variant")) {
            return Err(bad(c, "`variant` requires `object`"));
        }
        return Ok(None);
    };
    if !absent(p.get("type")) || !absent(p.get("category")) {
        return Err(bad(c, "choose either an object and variant or a category and type"));
    }
    let key = m.library_key(&name)?.ok_or_else(|| bad(c, format!("unknown object `{name}`")))?;
    Ok(Some(key.to_owned()))
}

pub(super) fn entry_of(c: &str, m: &Model, p: &Value) -> Result<(LibKind, String), String> {
    let object = selected_object(c, m, p)?;
    let ty = string(c, p, if object.is_some() { "variant" } else { "type" })?;
    match (string(c, p, "category")?, object, ty) {
        (Some(cat), None, Some(ty)) => {
            let cat = category(&cat);
            let names = m.type_names(&cat);
            if !names.contains(&ty.as_str()) {
                return Err(bad(c, format!("there is no {cat} type `{ty}`{}", known_names(&names))));
            }
            // A grid's type is a library entry of its own, not a `type:grid` of the model's types.
            let kind = if cat == "grid" { LibKind::GridType } else { LibKind::Type(cat) };
            Ok((kind, ty))
        }
        (None, Some(f), None) => Ok((LibKind::Object, f)),
        (None, Some(f), Some(ty)) => {
            let fam = &m.objects[&f];
            if !fam.types.contains_key(&ty) {
                let names: Vec<&str> = fam.types.keys().map(String::as_str).collect();
                return Err(bad(c, format!("object `{f}` has no variant `{ty}`{}", known_names(&names))));
            }
            Ok((LibKind::ObjectVariant, format!("{f}: {ty}")))
        }
        _ => Err(bad(c, "give `category` and `type`, or `object` with an optional `variant`")),
    }
}

/// What `rename` changes: an element, the default `{3D}` before it is one, one of the schedules every project has, an object,
/// or a type of a category or an object.
pub(super) enum RenameTarget {
    Element(Id),
    Default3D,
    /// A level's own floor or ceiling plan, made a `PlanView` the first time it is renamed.
    PrimaryPlan {
        level: Id,
        ceiling: bool,
    },
    BuiltinSchedule(&'static str),
    Object(String),
    Type {
        category: Option<String>,
        object: Option<String>,
        name: String,
    },
}

/// The element `id`, as `rename` reads what it can rename: its kind and the name it has.
pub(super) fn rename_of_element(c: &str, m: &Model, id: Id) -> Result<(RenameTarget, &'static str, String), String> {
    let (kind, from) = match m.elements.get(id) {
        Some(Element::Level(l)) => ("level", l.name.clone()),
        Some(Element::Sheet(sh)) => ("sheet", sh.name.clone()),
        Some(Element::Schedule(sc)) => ("schedule", sc.name.clone()),
        Some(Element::PlanView(v)) => ("view", v.name.clone()),
        Some(Element::Section(v) | Element::Elevation(v)) => ("view", v.name.clone()),
        Some(Element::DetailView(v)) => ("view", v.name.clone()),
        Some(Element::View3D(v)) => ("view", v.name.clone()),
        Some(Element::PanelSchedule(v)) => ("view", v.name.clone()),
        Some(Element::RebarDetail(v)) => ("view", v.name.clone()),
        Some(e) => return Err(bad(c, format!("{} {id} can't be renamed", e.category()))),
        None => return Err(bad(c, format!("no element {id}"))),
    };
    Ok((RenameTarget::Element(id), kind, from))
}

/// What `rename`'s selectors name, its kind and its name now: one selector, as `rename`'s parameters say.
pub(super) fn rename_target(c: &str, m: &Model, p: &Value) -> Result<(RenameTarget, &'static str, String), String> {
    let has = |k: &str| p.get(k).is_some_and(|v| !v.is_null());
    let object = selected_object(c, m, p)?;
    let cat = string(c, p, "category")?;
    let ty = string(c, p, if object.is_some() { "variant" } else { "type" })?;
    let selectors = [has("id"), has("view"), has("schedule"), has("sheet"), has("level"), object.is_some(), cat.is_some()]
        .into_iter()
        .filter(|b| *b)
        .count();
    if selectors != 1 {
        return Err(bad(c, "name one thing: `id`, `view`, `schedule`, `sheet`, `level`, `object` or `category`"));
    }
    if ty.is_some() && object.is_none() && cat.is_none() {
        return Err(bad(c, "`type` needs `category` or `object`"));
    }
    if has("plan") && !has("level") {
        return Err(bad(c, "`plan` needs `level`: the level whose own plan to rename"));
    }
    if has("id") {
        let id = element_id(c, m, &p["id"])?;
        return rename_of_element(c, m, id);
    }
    if has("level") {
        let (floor, view) = plan_param(c, m, p, "level")?;
        if view.is_some() {
            return Err(bad(c, "`level` names a level, not one of its plan views"));
        }
        let level = m.elements.id(floor).ok_or_else(|| bad(c, "there's no such level"))?;
        let ceiling = choice(c, p, "plan", &["floor", "ceiling"], "floor")? == "ceiling";
        let from = if ceiling { m.ceiling_view_name(level) } else { m.view_name(level) }.unwrap_or_default().to_string();
        return Ok((RenameTarget::PrimaryPlan { level, ceiling }, "view", from));
    }
    if has("view") {
        let v = &p["view"];
        let name = match v {
            Value::String(n) => Some(n.as_str()),
            _ => None,
        };
        if let Some(name) = name {
            if name == "{3D}" || name.eq_ignore_ascii_case("3D") {
                return Ok(match m.default_3d() {
                    Some(id) => {
                        let (target, _, _) = rename_of_element(c, m, id)?;
                        (target, "view", "{3D}".to_string())
                    }
                    None => (RenameTarget::Default3D, "view", "{3D}".to_string()),
                });
            }
            if let Some(id) = m.view_named(name) {
                return rename_of_element(c, m, id);
            }
            // A view by its id, given as text.
            if let Ok(n) = name.parse::<u32>()
                && let Ok(id) = element_id(c, m, &json!(n))
            {
                return rename_of_element(c, m, id);
            }
            return Err(bad(c, format!("there's no view `{name}`")));
        }
        let id = element_id(c, m, v)?;
        return rename_of_element(c, m, id);
    }
    if has("schedule") {
        let name = string(c, p, "schedule")?.ok_or_else(|| bad(c, "`schedule` is a name"))?;
        if let Some((cat, _)) = schedule::builtin(None, Some(&name)) {
            return Ok((RenameTarget::BuiltinSchedule(cat), "schedule", schedule::standard(m, cat).1.name));
        }
        if let Some(id) = schedule::named(m, &name) {
            return match m.elements.get(id) {
                Some(Element::Schedule(sc)) => Ok((RenameTarget::Element(id), "schedule", sc.name.clone())),
                _ => Err(bad(c, format!("`{name}` isn't a schedule"))),
            };
        }
        if let Ok(n) = name.parse::<u32>()
            && let Ok(id) = element_id(c, m, &json!(n))
            && matches!(m.elements.get(id), Some(Element::Schedule(_)))
        {
            return rename_of_element(c, m, id);
        }
        return Err(bad(c, format!("there's no schedule `{name}`")));
    }
    if has("sheet") {
        let name = string(c, p, "sheet")?.ok_or_else(|| bad(c, "`sheet` is a number or a name"))?;
        if let Some(id) = m.sheet_numbered(&name) {
            return rename_of_element(c, m, id);
        }
        if let Ok(n) = name.parse::<u32>()
            && let Ok(id) = element_id(c, m, &json!(n))
        {
            return rename_of_element(c, m, id);
        }
        return Err(bad(c, format!("there's no sheet `{name}`")));
    }
    // An object or a type.
    match (object, ty, cat) {
        (Some(f), Some(t), None) => {
            let fam = m.objects.get(&f).ok_or_else(|| bad(c, format!("there is no object `{f}`")))?;
            if !fam.types.contains_key(&t) {
                return Err(bad(c, format!("object `{f}` has no variant `{t}`")));
            }
            Ok((RenameTarget::Type { category: None, object: Some(f), name: t.clone() }, "variant", t))
        }
        (Some(f), None, None) => {
            if !m.objects.contains_key(&f) {
                return Err(bad(c, format!("there is no object `{f}`")));
            }
            Ok((RenameTarget::Object(f.clone()), "object", f))
        }
        (None, Some(t), Some(k)) => {
            let k = category(&k);
            if !m.type_names(&k).contains(&t.as_str()) {
                return Err(bad(c, format!("there is no {k} type `{t}`")));
            }
            Ok((RenameTarget::Type { category: Some(k), object: None, name: t.clone() }, "type", t))
        }
        (None, None, Some(_)) => Err(bad(c, "`category` needs `type`: the type to rename")),
        (None, Some(_), None) => Err(bad(c, "`type` needs `category` or `object`")),
        (Some(_), Some(_), Some(_)) => Err(bad(c, "give `object` and `variant`, or `category` and `type`, not all three")),
        (Some(_), None, Some(_)) => Err(bad(c, "give `object` alone, or `object` and `variant`, or `category` and `type`")),
        (None, None, None) => Err(bad(c, "name one thing: `id`, `view`, `schedule`, `sheet`, `object` or `category`")),
    }
}

pub(super) fn rename(s: &mut Session, p: &Value) -> R {
    let c = "rename";
    only(c, p, &["id", "view", "schedule", "sheet", "level", "plan", "object", "variant", "category", "type", "rename"])?;
    let raw = string(c, p, "rename")?.ok_or_else(|| bad(c, "`rename` is required: the new name"))?;
    let to = raw.trim();
    if to.is_empty() {
        return Err(bad(c, "a name can't be empty"));
    }
    let to = to.to_string();
    let (target, kind, from) = rename_target(c, &s.model, p)?;
    // A name the commands read as the 3D view is no other view's.
    let is_3d = matches!(target, RenameTarget::Default3D)
        || matches!(target, RenameTarget::Element(id) if matches!(s.model.elements.get(id), Some(Element::View3D(_))));
    if matches!(kind, "view" | "level") && !is_3d && (to == "{3D}" || to.eq_ignore_ascii_case("3D")) {
        return Err(bad(c, "`{3D}` and `3D` name the 3D view"));
    }
    // A sheet's number stays; a name that is another sheet's number would make `sheet_numbered` ambiguous.
    if kind == "sheet"
        && let RenameTarget::Element(id) = &target
        && s.model.sheets().into_iter().any(|other| other != *id && s.model.sheet(other).is_some_and(|sh| sh.number == to))
    {
        return Err(bad(c, format!("`{to}` is another sheet's number; a sheet's name can't be one")));
    }
    // One of the seven built-ins is one category's: another's name would make `schedule::named` find the wrong one.
    let standard_schedule = match &target {
        RenameTarget::BuiltinSchedule(cat) => Some((*cat).to_string()),
        RenameTarget::Element(id) => match s.model.elements.get(*id) {
            Some(Element::Schedule(sc)) if sc.standard => Some(sc.category()),
            _ => None,
        },
        _ => None,
    };
    if let Some(cat) = standard_schedule
        && let Some((other, _)) = schedule::builtin(Some(&to), None)
        && other != cat
    {
        return Err(bad(c, format!("`{to}` names the {other}s' built-in schedule, and this one is of {cat}s")));
    }
    if from == to {
        return Ok(json!({"kind": kind, "from": from, "to": to, "created": false}));
    }
    let mut created = false;
    let mut id = None;
    match target {
        RenameTarget::Element(one) => {
            // A schedule every project has, from a file before the flag, keeps its category when renamed.
            let standard = matches!(s.model.elements.get(one), Some(Element::Schedule(sc)) if sc.standard
                || schedule::builtin(Some(&from), None).is_some_and(|(of, _)| of == sc.category()));
            modify(s, &json!({"id": one, "name": to}))?;
            if standard && let Some(Element::Schedule(sc)) = s.model_mut().elements.get_mut(one) {
                sc.standard = true;
            }
            id = Some(one);
        }
        RenameTarget::Default3D => {
            let mut view = View3D::default_view();
            view.name = to.clone();
            id = Some(s.model_mut().insert(Element::View3D(view)));
            created = true;
        }
        RenameTarget::PrimaryPlan { level, ceiling } => match s.model.primary_plan(level, ceiling) {
            Some(one) => {
                modify(s, &json!({"id": one, "name": to}))?;
                id = Some(one);
            }
            None => {
                let m = &s.model;
                let l = m.level(level).ok_or_else(|| bad(c, "there's no such level"))?;
                let level_guid = m.guid(level);
                let view = PlanView {
                    level: level_guid,
                    name: to.clone(),
                    primary: true,
                    level_annotations: false,
                    ceiling,
                    view_range: l.view_range,
                    crop: l.crop,
                    crop_visible: l.crop_visible,
                    graphics: l.graphics.clone(),
                    parent: Some(level_guid),
                    section_box: l.section_box,
                    underlay: l.underlay.clone(),
                    scope_box: l.view_scope_box,
                };
                id = Some(s.model_mut().insert(Element::PlanView(view)));
                created = true;
            }
        },
        RenameTarget::BuiltinSchedule(cat) => match schedule::standard_id(&s.model, cat) {
            Some(one) => {
                modify(s, &json!({"id": one, "name": to}))?;
                if let Some(Element::Schedule(sc)) = s.model_mut().elements.get_mut(one) {
                    sc.standard = true;
                }
                id = Some(one);
            }
            None => {
                let (_, mut sc) = schedule::standard(&s.model, cat);
                sc.name = to.clone();
                sc.standard = true;
                id = Some(s.model_mut().insert(Element::Schedule(sc)));
                created = true;
            }
        },
        RenameTarget::Object(from) => {
            edit_definition(s, &json!({"name": from, "rename": to}))?;
        }
        RenameTarget::Type { category, object, name } => {
            let params = match (category, object) {
                (Some(k), _) => json!({"category": k, "type": name, "name": to}),
                (None, Some(f)) => json!({"object": f, "variant": name, "name": to}),
                (None, None) => return Err(bad(c, "a type needs `category` or `object`")),
            };
            rename_type(s, &params)?;
        }
    }
    let mut out = json!({"kind": kind, "from": from, "to": to});
    if let Some(id) = id {
        out["id"] = json!(id);
    }
    if created {
        out["created"] = json!(true);
    }
    Ok(out)
}

pub(super) fn delete_type(s: &mut Session, p: &Value) -> R {
    let c = "delete_type";
    only(c, p, &["category", "type", "object", "variant"])?;
    let m = &s.model;
    let (kind, name) = entry_of(c, m, p)?;
    let label = kind.label();
    let used = m.library_uses().get(&(kind.clone(), name.clone())).copied().unwrap_or(0);
    if used > 0 {
        return Err(bad(
            c,
            format!("{label} `{name}` is used {used} time{}: change or delete what uses it first", if used == 1 { "" } else { "s" }),
        ));
    }
    match &kind {
        // A project needs no framing type: `frame` makes one again. Nor an opening surround.
        LibKind::Type(cat) if !matches!(cat.as_str(), "framing" | "openingsurround") && m.type_names(cat).len() <= 1 => {
            return Err(bad(c, format!("`{name}` is the last {label}: a {cat} needs one; make another first")));
        }
        LibKind::GridType if m.grid_types.len() <= 1 => {
            return Err(bad(c, format!("`{name}` is the last {label}: a grid needs one; make another first")));
        }
        LibKind::ObjectVariant if name.split_once(": ").and_then(|(f, _)| m.objects.get(f)).is_some_and(|f| f.types.len() <= 1) => {
            return Err(bad(c, format!("`{name}` is the last variant. Delete the object instead")));
        }
        _ => {}
    }
    s.model_mut().remove_entry(&kind, &name);
    Ok(json!({"deleted": {"kind": label, "name": name}}))
}

pub(super) fn rename_type(s: &mut Session, p: &Value) -> R {
    let c = "rename_type";
    only(c, p, &["category", "type", "object", "variant", "name"])?;
    let to = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: the type's new name"))?;
    let (kind, from) = entry_of(c, &s.model, p)?;
    if kind == LibKind::Object {
        return Err(bad(c, "give a variant or use rename for the whole object"));
    }
    let label = kind.label();
    // An object's type is `object: variant` in the library.
    let (to_entry, to) = match (&kind, from.split_once(": ")) {
        (LibKind::ObjectVariant, Some((f, _))) => (format!("{f}: {to}"), to),
        _ => (to.clone(), to),
    };
    if to_entry == from {
        return Ok(json!({"renamed": {"kind": label, "from": from, "to": to}}));
    }
    let m = s.model_mut();
    if m.library_names().iter().any(|(k, n)| *k == kind && *n == to_entry) {
        return Err(bad(c, format!("there's already a {label} `{to}`")));
    }
    if !m.move_entry(&kind, &from, &to_entry) {
        return Err(bad(c, format!("there is no {label} `{from}`")));
    }
    rename_entry(m, &kind, &from, &to_entry);
    let shown = |n: &str| n.split_once(": ").filter(|_| kind == LibKind::ObjectVariant).map_or(n, |(_, t)| t).to_string();
    Ok(json!({"renamed": {"kind": label, "from": shown(&from), "to": to}}))
}

/// How many passes Purge Unused makes at most: what a pass takes out may leave more unused (an object's material), a few deep.
pub(super) const PURGE_PASSES: usize = 16;

pub(super) fn purge(s: &mut Session, p: &Value) -> R {
    let c = "purge";
    let kinds: Vec<String> = match p.get("kinds") {
        v if absent(v) => vec!["type".into(), "object".into()],
        Some(Value::Array(a)) => a
            .iter()
            .map(|k| {
                k.as_str()
                    .filter(|k| crate::library::PURGE_KINDS.contains(k))
                    .map(String::from)
                    .ok_or_else(|| bad(c, format!("`kinds` holds {}, not {k}", crate::library::PURGE_KINDS.join(", "))))
            })
            .collect::<Result<_, _>>()?,
        Some(v) => return Err(bad(c, format!("`kinds` is a list of what to purge, not {v}"))),
        None => vec!["type".into(), "object".into()],
    };
    let dry_run = flag(c, p, "dry_run")?;
    let keep = purge_keep(c, p)?;
    let kept = |kind: &LibKind, name: &str| {
        let label = kind.label();
        keep.iter().any(|(k, n)| {
            (*k == label && n == name)
                || (*kind == LibKind::ObjectVariant && k == "object" && name.strip_prefix(n.as_str()).is_some_and(|t| t.starts_with(": ")))
        })
    };
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    // On a copy, pass by pass: the list of a dry run is what the run would take out.
    let mut model = (*s.model).clone();
    let mut removed: Vec<(LibKind, String)> = Vec::new();
    for _ in 0..PURGE_PASSES {
        let pass: Vec<(LibKind, String)> = model.unused_entries(&kinds).into_iter().filter(|(k, n)| !kept(k, n)).collect();
        if pass.is_empty() {
            break;
        }
        for (kind, name) in pass {
            if model.remove_entry(&kind, &name) {
                removed.push((kind, name));
            }
        }
    }
    if !dry_run && !removed.is_empty() {
        *s.model_mut() = model;
    }
    let listed: Vec<Value> = removed.iter().map(|(k, n)| json!({"kind": k.label(), "name": n})).collect();
    Ok(json!({"removed": listed, "count": listed.len(), "dry_run": dry_run}))
}

/// `purge`'s `keep`: the entries to leave, each a kind and a name as `removed` lists them.
pub(super) fn purge_keep(c: &str, p: &Value) -> Result<Vec<(String, String)>, String> {
    let wrong = |v: &Value| bad(c, format!("`keep` is a list of {{kind, name}}, as `removed` lists them, not {v}"));
    match p.get("keep") {
        v if absent(v) => Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => a
            .iter()
            .map(|e| match (e.get("kind").and_then(Value::as_str), e.get("name").and_then(Value::as_str)) {
                (Some(k), Some(n)) => Ok((k.to_string(), n.to_string())),
                _ => Err(wrong(e)),
            })
            .collect(),
        Some(v) => Err(wrong(v)),
        None => Ok(Vec::new()),
    }
}
