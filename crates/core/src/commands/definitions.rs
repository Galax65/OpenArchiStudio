//! Parameters, shared parameters, favorites and the definition of an object.

use super::*;

pub(crate) fn parameter(s: &mut Session, p: &Value) -> R {
    let c = "parameter";
    only(
        c,
        p,
        &[
            "name",
            "kind",
            "categories",
            "sets",
            "classification",
            "rename",
            "delete",
            "description",
            "group",
            "read_only",
            "scope",
            "dictionary",
            "vary_by_group",
        ],
    )?;
    let name = string(c, p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` is required"))?;
    let m = s.model_mut();
    // Off the categories `gone`, the ones it was for: their elements' values of `name`, and their
    // schedules' column of it, and filtering and sorting by it. A component's value of its object's
    // parameter of that name is its object's, and stays.
    let clear = |m: &mut Model, name: &str, gone: &[String]| {
        let Model { objects, elements, model_groups, detail_groups, .. } = m;
        // Group types' members too, so a group stays as its type has it.
        let held = model_groups.values_mut().chain(detail_groups.values_mut()).flat_map(|t| t.members.iter_mut().map(|x| &mut x.element));
        for e in elements.values_mut().chain(held) {
            if let Element::Schedule(sc) = e {
                if gone.contains(&sc.category()) {
                    sc.fields.retain(|f| f.name != name || f.formula.is_some());
                    sc.filters.retain(|f| f.field != name);
                    sc.sort.retain(|s| s.field != name);
                }
                continue;
            }
            let (cat, object) = (e.category(), e.object_ref().and_then(|(f, _)| objects.get(f)));
            if !gone.iter().any(|g| g == cat) || object.is_some_and(|f| f.parameters.iter().any(|q| q.name == name)) {
                continue;
            }
            if let Some(params) = e.params_mut() {
                params.remove(name);
            }
        }
        if gone.iter().any(|g| g == crate::materials::CATEGORY) {
            m.materials.values_mut().for_each(|x| {
                x.parameters.remove(name);
            });
        }
    };
    // A view filter with a rule on it keeps it: taking it away would change what the filter picks out.
    let in_use = |m: &Model, name: &str, gone: &[String]| {
        m.view_filters
            .iter()
            .find(|(_, f)| f.categories.iter().any(|k| gone.contains(k)) && f.rules.iter().any(|r| r.field == name))
            .map(|(n, _)| bad(c, format!("view filter `{n}` has a rule on `{name}`; take the rule off before the parameter goes")))
    };
    if flag(c, p, "delete")? {
        let Some(was) = m.parameters.get(&name).cloned() else {
            return Err(bad(c, format!("there's no parameter `{name}`")));
        };
        if let Some(e) = in_use(m, &name, &was.categories) {
            return Err(e);
        }
        m.parameters.remove(&name);
        clear(m, &name, &was.categories);
        return Ok(json!({"deleted": name}));
    }
    let mut param: ProjectParameter = m.parameters.get(&name).cloned().unwrap_or_default();
    if let Some(v) = p.get("description").filter(|v| !v.is_null()) {
        param.description = v.as_str().ok_or_else(|| bad(c, "`description` is text"))?.to_string();
    }
    // One of Revit's groups by its name or heading, else a heading of the project's own; blank, none.
    if let Some(v) = p.get("group").filter(|v| !v.is_null()) {
        param.group = crate::object::Under::read(v.as_str().ok_or_else(|| bad(c, "`group` is text"))?);
    }
    if let Some(v) = p.get("read_only").filter(|v| !v.is_null()) {
        param.read_only = v.as_bool().ok_or_else(|| bad(c, "`read_only` is true or false"))?;
    }
    match p.get("dictionary") {
        Some(Value::Null) => param.dictionary = None,
        Some(v) => {
            return Err(bad(
                c,
                format!(
                    "`dictionary` only takes null, which makes it a project parameter, not {v}; `parameter_import` brings a dictionary's"
                ),
            ));
        }
        None => {}
    }
    if let Some(v) = p.get("kind").filter(|v| !v.is_null()) {
        let kind: ParameterKind = serde_json::from_value(v.clone())
            .map_err(|_| bad(c, format!("`kind`: {v} isn't one of text, number, integer, length, area, volume, angle, yesno")))?;
        // Values of it: its categories' elements' own (a component's of its object's parameter of
        // that name aren't).
        let Model { objects, elements, .. } = &*m;
        let valued = elements.values().any(|e| {
            let theirs = e.object_ref().and_then(|(f, _)| objects.get(f)).is_some_and(|f| f.parameters.iter().any(|q| q.name == name));
            param.categories.iter().any(|k| k == e.category()) && !theirs && e.params().is_some_and(|ps| ps.contains_key(&name))
        }) || !param.type_values.is_empty()
            || m.materials.values().any(|x| x.parameters.contains_key(&name));
        if kind != param.kind && valued {
            return Err(bad(c, format!("`{name}` has values of its kind; take them away before it holds another")));
        }
        param.kind = kind;
    }
    if let Some(v) = p.get("categories").filter(|v| !v.is_null()) {
        let list: Vec<String> =
            serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`categories` is a list of categories, not {v}")))?;
        if let Some(k) = list.iter().find(|k| !PARAMETER_CATEGORIES.contains(&category(k).as_str())) {
            return Err(bad(c, format!("`{k}` isn't a category it can be for; there are {}", PARAMETER_CATEGORIES.join(", "))));
        }
        let mut list: Vec<String> = list.iter().map(|k| category(k)).collect();
        list.sort();
        list.dedup();
        let gone: Vec<String> = param.categories.iter().filter(|k| !list.contains(k)).cloned().collect();
        if let Some(e) = in_use(m, &name, &gone) {
            return Err(e);
        }
        clear(m, &name, &gone);
        param.sets.retain(|k, _| list.contains(k));
        param.categories = list;
        crate::parameters::keep_type_values_of_categories(m, &mut param);
    }
    let mut reply = json!({});
    if let Some(v) = p.get("vary_by_group").filter(|v| !v.is_null()) {
        let vary = v.as_bool().ok_or_else(|| bad(c, format!("`vary_by_group` is true or false, not {v}")))?;
        // Aligned again: each group's members take their type's value.
        if param.vary_by_group && !vary {
            reply["aligned"] = json!(crate::groups::align(m, &name));
        }
        param.vary_by_group = vary;
    }
    if let Some(v) = p.get("scope").filter(|v| !v.is_null()) {
        let scope: Scope = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`scope` is instance or type, not {v}")))?;
        if scope != param.scope {
            let (word, n) = crate::parameters::switch_scope(m, &name, &mut param, scope);
            reply[word] = json!(n);
        }
    }
    if let Some(v) = p.get("sets").filter(|v| !v.is_null()) {
        let map = v
            .as_object()
            .filter(|o| o.len() <= PARAMETER_CATEGORIES.len())
            .ok_or_else(|| bad(c, format!("`sets` maps a category to the property set its values go in, not {v}")))?;
        for (k, set) in map {
            match set {
                Value::Null => {
                    param.sets.remove(&category(k));
                }
                Value::String(n) => {
                    param.sets.insert(category(k), n.clone());
                }
                _ => return Err(bad(c, format!("`sets`: {k}'s set is a name, or null, not {set}"))),
            }
        }
    }
    if let Some(v) = p.get("classification") {
        param.classification = match v {
            Value::Null => None,
            v => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`classification` is {{system, edition?}}: {e}")))?),
        };
    }
    let name = match string(c, p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && m.parameters.contains_key(&to) {
                return Err(bad(c, format!("there's a parameter `{to}` already")));
            }
            if to != name
                && let Some(f) = crate::parameters::object_tied(m, &name)
            {
                return Err(bad(c, format!("object `{f}` has `{name}` tied to its definition, under this name; it has to keep it")));
            }
            m.parameters.remove(&name);
            m.library.renamed(&LibKind::Parameter, &name, &to);
            for b in &mut m.classification.bindings {
                for slot in std::iter::once(&mut b.parameter).chain(b.title.as_mut()) {
                    if *slot == name {
                        *slot = to.clone();
                    }
                }
            }
            for f in m.view_filters.values_mut().filter(|f| f.categories.iter().any(|k| param.categories.contains(k))) {
                f.rules.iter_mut().filter(|r| r.field == name).for_each(|r| r.field = to.clone());
            }
            for x in m.materials.values_mut() {
                if let Some(v) = x.parameters.remove(&name) {
                    x.parameters.insert(to.clone(), v);
                }
            }
            for e in m.elements.values_mut() {
                if let Element::Tag(t) = e
                    && t.label.as_deref() == Some(name.as_str())
                {
                    t.label = Some(to.clone());
                }
                if let Element::Schedule(sc) = e {
                    if param.categories.contains(&category(&sc.of)) {
                        for f in &mut sc.fields {
                            if let Some(text) = &mut f.formula {
                                *text = crate::parameters::rename_in_formula(text, &name, &to);
                            }
                        }
                        let swap = |n: &mut String| {
                            if *n == name {
                                *n = to.clone();
                            }
                        };
                        sc.fields.iter_mut().filter(|f| f.formula.is_none()).for_each(|f| swap(&mut f.name));
                        sc.filters.iter_mut().for_each(|f| swap(&mut f.field));
                        sc.sort.iter_mut().for_each(|s| swap(&mut s.field));
                    }
                    continue;
                }
                let cat = e.category();
                if param.categories.iter().any(|k| k == cat)
                    && let Some(params) = e.params_mut()
                    && let Some(v) = params.remove(&name)
                {
                    params.insert(to.clone(), v);
                }
            }
            // And group types' members, so a group stays as its type has it.
            for e in crate::groups::member_elements_mut(m) {
                if param.categories.iter().any(|k| k == e.category())
                    && let Some(params) = e.params_mut()
                    && let Some(v) = params.remove(&name)
                {
                    params.insert(to.clone(), v);
                }
            }
            to
        }
        None => name,
    };
    m.parameters.insert(name.clone(), param.clone());
    reply["name"] = json!(name);
    reply["parameter"] = json!(param);
    Ok(reply)
}

/// What `form`, `symbol`, `delete_form` and `delete_symbol` did, for `dry_run`'s `changes`.
#[derive(Default)]
pub(super) struct Patches {
    pub(super) forms_replaced: usize,
    pub(super) forms_patched: Vec<Id>,
    pub(super) forms_deleted: Vec<Id>,
    pub(super) symbols_replaced: usize,
    pub(super) symbols_patched: Vec<Id>,
    pub(super) symbols_deleted: Vec<Id>,
    pub(super) planes_replaced: usize,
    pub(super) planes_patched: Vec<Id>,
    pub(super) planes_deleted: Vec<String>,
    pub(super) lines_replaced: usize,
    pub(super) lines_patched: Vec<Id>,
    pub(super) lines_deleted: Vec<String>,
    pub(super) dimensions_replaced: usize,
    pub(super) dimensions_patched: Vec<Id>,
    pub(super) dimensions_deleted: Vec<Id>,
    /// Dimensions taken away with what they measured to, or for measuring to nothing (`invalid_dimensions`).
    pub(super) dimensions_dropped: usize,
    /// Parameters `parameter` renamed, from and to.
    pub(super) params_renamed: Vec<(String, String)>,
    /// What changes the components of the object: values moved onto them or off them, renamed, taken away.
    pub(super) component_ops: Vec<ComponentOp>,
    /// Nested objects loaded (by name), taken away; nested instances replaced (how many), patched, added, deleted.
    pub(super) nested_loaded: Vec<String>,
    pub(super) nested_deleted: Vec<String>,
    pub(super) instances_replaced: usize,
    pub(super) instances_patched: Vec<Id>,
    pub(super) instances_added: usize,
    pub(super) instances_deleted: Vec<Id>,
    /// The shared nested objects a load asked about (the target had them otherwise).
    pub(super) shared_asked: Vec<String>,
}

/// A change to one component's (or object door's or window's) own values, which an edit of its object's parameters makes.
pub(super) enum ComponentOp {
    Set(Id, String, Value),
    Remove(Id, String),
    Rename(Id, String, String),
}

impl ComponentOp {
    pub(super) fn apply(&self, m: &mut Model) {
        let id = match self {
            ComponentOp::Set(id, ..) | ComponentOp::Remove(id, _) | ComponentOp::Rename(id, ..) => *id,
        };
        let Some(ps) = m.elements.get_mut(id).and_then(Element::params_mut) else { return };
        match self {
            ComponentOp::Set(_, k, v) => {
                ps.insert(k.clone(), v.clone());
            }
            ComponentOp::Remove(_, k) => {
                ps.remove(k);
            }
            ComponentOp::Rename(_, from, to) => {
                if let Some(v) = ps.remove(from) {
                    ps.insert(to.clone(), v);
                }
            }
        }
    }
}

/// An element of an object: its id, its type and its own values.
pub(super) type ObjectUser<'a> = (Id, &'a str, Option<&'a BTreeMap<String, Value>>);

/// Each element of object `object`, with its type and its own values.
pub(super) fn object_users<'a>(m: &'a Model, object: &str) -> Vec<ObjectUser<'a>> {
    m.elements.iter().filter_map(|(id, e)| e.object_ref().filter(|(f, _)| *f == object).map(|(_, t)| (*id, t, e.params()))).collect()
}

/// One parameter of object `f` (`object` in `m`) edited as Revit's Edit Parameter does, or added: `patch` merged over what
/// it holds (`null` taking a field away), then renamed (`rename`, keeping its GUID, every formula and reference following
/// it) and switched between type and instance with what its types and components hold moved, not lost: type to instance,
/// each component takes its type's value (a type with none placed loses it); instance to type, each type takes the value
/// its components agree on, refused where they don't. A shared parameter's name and kind are its definition's.
pub(super) fn patch_parameter(
    c: &str,
    object: &str,
    f: &mut crate::object::ObjectDefinition,
    m: &Model,
    patch: &Value,
    patches: &mut Patches,
) -> Result<(), String> {
    let Value::Object(map) = patch else {
        return Err(bad(c, format!("`parameter` must be {{name, …the parameter's fields}}, not {patch}")));
    };
    let name = map.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
    let name = name.ok_or_else(|| bad(c, "`parameter` needs the parameter's `name`"))?.to_string();
    let mut fields = map.clone();
    fields.remove("name");
    let rename = match fields.remove("rename") {
        None | Some(Value::Null) => None,
        Some(Value::String(to)) if !to.trim().is_empty() => Some(to.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`parameter`: `rename` is the parameter's new name, not {v}"))),
    };
    // One of Revit's groups, or a heading of the object's own: one line of text.
    if let Some(g) = fields.get("group").filter(|g| !g.is_null())
        && !g.as_str().and_then(crate::object::Under::read).is_some_and(|u| u.check("").is_ok())
    {
        let groups: Vec<&str> = crate::object::Group::ALL.iter().map(|g| g.key()).collect();
        return Err(bad(
            c,
            format!(
                "parameter `{name}`: `group` is one of {}, or a heading of its own up to {MAX_TEXT} characters on one line, not {g}",
                groups.join(", ")
            ),
        ));
    }
    let at = f.parameters.iter().position(|q| q.name == name);
    let was = at.and_then(|i| f.parameters.get(i).cloned());
    let mut whole = match &was {
        Some(q) => serde_json::to_value(q).map_err(|e| bad(c, e))?,
        None => json!({}),
    };
    merge(&mut whole, &Value::Object(fields));
    whole["name"] = json!(name);
    let now: crate::object::Parameter =
        serde_json::from_value(whole).map_err(|e| bad(c, format!("parameter `{name}` of object \"{object}\": {e}")))?;
    if let Some(q) = &was
        && q.shared.is_some()
        && q.shared == now.shared
    {
        if q.kind != now.kind {
            return Err(bad(
                c,
                format!("parameter `{name}` is shared: its kind is its shared definition's; take `shared` off to change it"),
            ));
        }
        if rename.is_some() {
            return Err(bad(
                c,
                format!("parameter `{name}` is shared: its name is its shared definition's; take `shared` off to rename it"),
            ));
        }
    }
    let switched = was.as_ref().is_some_and(|q| q.instance != now.instance);
    match at {
        Some(i) => f.parameters[i] = now.clone(),
        None => f.parameters.push(now.clone()),
    }
    let users = object_users(m, object);
    if switched && now.instance {
        // Type to instance: each component takes its type's value as its own, unless it holds one.
        for (id, ty, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                continue;
            }
            if let Some(v) = f.types.get(*ty).and_then(|t| t.get(&name)) {
                patches.component_ops.push(ComponentOp::Set(*id, name.clone(), v.clone()));
            }
        }
        f.types.values_mut().for_each(|t| {
            t.remove(&name);
        });
    } else if switched {
        // Instance to type: each type takes what its components hold, the object's value where they hold none of their own.
        let default = was.as_ref().map(|q| q.value.clone()).unwrap_or_default();
        let read = |v: &Value| crate::object::read(&now, v).map_err(|e| bad(c, e));
        let mut by_type: BTreeMap<&str, Vec<(Id, Value)>> = BTreeMap::new();
        for (id, ty, own) in &users {
            let v = own.and_then(|o| o.get(&name)).cloned().unwrap_or_else(|| default.clone());
            by_type.entry(ty).or_default().push((*id, v));
        }
        for (ty, held) in by_type {
            let Some((_, first)) = held.first() else { continue };
            let first_val = read(first)?;
            let mut said = Vec::new();
            for (_, v) in &held {
                let x = read(v)?;
                if !said.contains(&x) {
                    said.push(x);
                }
            }
            if said.len() > 1 {
                let ids: Vec<String> = held.iter().map(|(id, _)| id.to_string()).collect();
                let vals: Vec<String> = said
                    .iter()
                    .map(|v| match v {
                        crate::object::Val::Number(x) => x.to_string(),
                        crate::object::Val::Text(t) => format!("`{t}`"),
                    })
                    .collect();
                return Err(bad(
                    c,
                    format!(
                        "parameter `{name}`: components {} of type `{ty}` hold {}; make them agree, or put them in types of their \
                         own, before it is a type parameter",
                        ids.join(", "),
                        vals.join(" and ")
                    ),
                ));
            }
            if first_val != read(&default)?
                && let Some(t) = f.types.get_mut(ty)
            {
                t.insert(name.clone(), first.clone());
            }
        }
        for (id, _, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                patches.component_ops.push(ComponentOp::Remove(*id, name.clone()));
            }
        }
    }
    // Given a formula, it is worked out from then on, as Revit's is: what its types and its components held of it goes.
    if now.driven().is_some() {
        f.types.values_mut().for_each(|t| {
            t.remove(&name);
        });
        patches.component_ops.retain(|op| !matches!(op, ComponentOp::Set(_, n, _) | ComponentOp::Remove(_, n) if *n == name));
        for (id, _, own) in &users {
            if own.is_some_and(|o| o.contains_key(&name)) {
                patches.component_ops.push(ComponentOp::Remove(*id, name.clone()));
            }
        }
    }
    if let Some(to) = rename
        && to != name
    {
        if f.parameters.iter().any(|q| q.name == to) {
            return Err(bad(c, format!("object \"{object}\" has a parameter `{to}` already")));
        }
        f.rename_parameter(&name, &to);
        for (id, _, _) in &users {
            patches.component_ops.push(ComponentOp::Rename(*id, name.clone(), to.clone()));
        }
        patches.params_renamed.push((name, to));
    }
    Ok(())
}

/// Parameter `name` of object `f` taken away, with its types' and its components' values of it; what still names it is
/// [`crate::object::ObjectDefinition::problems`]'s to refuse.
pub(super) fn delete_parameter(
    c: &str,
    object: &str,
    f: &mut crate::object::ObjectDefinition,
    m: &Model,
    name: &Value,
    patches: &mut Patches,
) -> Result<(), String> {
    let Some(name) = name.as_str() else {
        return Err(bad(c, format!("`delete_parameter` lists parameters' names, not {name}")));
    };
    let Some(at) = f.parameters.iter().position(|q| q.name == name) else {
        return Err(bad(c, format!("object \"{object}\" has no parameter `{name}` to delete")));
    };
    f.parameters.remove(at);
    f.view_bindings.remove(name);
    f.types.values_mut().for_each(|t| {
        t.remove(name);
    });
    for (id, _, own) in object_users(m, object) {
        if own.is_some_and(|o| o.contains_key(name)) {
            patches.component_ops.push(ComponentOp::Remove(id, name.to_string()));
        }
    }
    Ok(())
}

/// An object to load from `v`: `{path}` (an object file) or `{definition}` (an object as a file holds it), read strictly; and
/// the name it gives itself (`name`, else the file's, else the file's stem).
pub(super) fn object_source(c: &str, v: &Value) -> Result<(crate::object::ObjectDefinition, Option<String>), String> {
    let path = v.get("path").filter(|x| !x.is_null());
    let definition = v.get("definition").filter(|x| !x.is_null());
    let (mut fields, stem) = match (path, definition) {
        (Some(_), Some(_)) => return Err(bad(c, "choose either `path` or `definition`")),
        (Some(path), None) => {
            let path = PathBuf::from(path.as_str().ok_or_else(|| bad(c, "`path` is a file's path"))?);
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if size >= MAX_FILE {
                return Err(bad(c, format!("{} is too large ({size} bytes)", path.display())));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let loaded: Value =
                serde_json::from_str(&text).map_err(|e| bad(c, format!("{} has an invalid object definition: {e}", path.display())))?;
            let loaded = crate::files::decode_object(&path, loaded)?;
            let Value::Object(fields) = loaded else {
                return Err(bad(c, format!("{} must contain an object definition", path.display())));
            };
            (fields, path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        }
        (None, Some(Value::Object(fields))) => (fields.clone(), None),
        (None, Some(_)) => return Err(bad(c, "`definition` is an object as an object file holds it, an object")),
        (None, None) => return Err(bad(c, "the object to load: its `path` or its `definition`")),
    };
    let own = fields.remove("name").and_then(|n| n.as_str().map(str::to_string));
    let object = serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, format!("the object loaded: {e}")))?;
    let name = v.get("name").and_then(Value::as_str).map(str::to_string).or(own).or(stem);
    Ok((object, name))
}

/// Choose the project or incoming definition for each shared part.
pub(super) fn shared_answers(c: &str, v: Option<&Value>) -> Result<BTreeMap<String, crate::object::Keep>, String> {
    match v {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            bad(c, format!("`shared_nested` is {{name: \"project\" | \"object\"}}, which version of the shared part to use: {e}"))
        }),
    }
}

/// Object `f`'s nested objects and instances, as `p` asks: an object loaded into it (`nest`), the whole lists replaced
/// (`nested`, `nested_instances`), an instance patched or added (`nested_instance`), some taken away (`delete_nested`,
/// `delete_nested_instance`). `name` is the object's own, which it can't nest.
pub(super) fn nested_edits(
    c: &str,
    name: &str,
    f: &mut crate::object::ObjectDefinition,
    p: &Value,
    patches: &mut Patches,
) -> Result<(), String> {
    let field = |key: &str, e: serde_json::Error| bad(c, format!("`{key}`: {e}"));
    if let Some(v) = p.get("nested").filter(|v| !v.is_null()) {
        let mut list: Vec<crate::object::ObjectPart> = serde_json::from_value(v.clone()).map_err(|e| field("nested", e))?;
        crate::library::keep_parts(&mut f.nested, &mut list);
        f.nested = list;
    }
    if let Some(v) = p.get("nest").filter(|v| !v.is_null()) {
        if !v.is_object() {
            return Err(bad(c, "`nest` is {path | definition, name?, overwrite?, shared_nested?}: an object loaded into this one"));
        }
        let (incoming, given) = object_source(c, v)?;
        let nested_name = given.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let nested_name = nested_name.ok_or_else(|| bad(c, "`nest` needs the nested object's `name`"))?;
        if nested_name == name || incoming.nests(name) {
            return Err(bad(c, format!("`{nested_name}`: an object can't be loaded into itself, nor into an object it nests")));
        }
        let overwrite = match v.get("overwrite").and_then(Value::as_str) {
            None => None,
            Some("version") => Some(true),
            Some("version_and_values") => Some(false),
            Some("no") => {
                if f.nested_object(&nested_name).is_some() {
                    return Ok(());
                }
                None
            }
            Some(o) => return Err(bad(c, format!("`nest`'s `overwrite` is no, version or version_and_values, not `{o}`"))),
        };
        let answers = shared_answers(c, v.get("shared_nested"))?;
        let done =
            crate::object::nested::nest_with_instances(&mut f.nested, &mut f.nested_instances, &nested_name, incoming, overwrite, &answers)
                .map_err(|e| bad(c, e))?;
        patches.shared_asked.extend(done.shared_asked);
        patches.nested_loaded.extend(done.shared_added);
        if !done.unchanged {
            patches.nested_loaded.push(nested_name);
        }
    }
    // A host given by its name, as the Work Plane dialog names it, is that plane.
    let named_host = |f: &crate::object::ObjectDefinition, v: &mut Value| -> Result<(), String> {
        if let Some(Value::String(h)) = v.get("host") {
            let found = f.plane_set().by_name(h).ok_or_else(|| bad(c, format!("there's no plane `{h}` to place on")))?;
            v["host"] = serde_json::to_value(found).map_err(|e| bad(c, e))?;
        }
        Ok(())
    };
    if let Some(Value::Array(list)) = p.get("nested_instances") {
        let mut list = list.clone();
        for v in &mut list {
            named_host(f, v)?;
        }
        let mut given: Vec<crate::object::PartPlacement> =
            serde_json::from_value(Value::Array(list)).map_err(|e| field("nested_instances", e))?;
        crate::library::keep_parts(&mut f.nested_instances, &mut given);
        patches.instances_replaced = given.len();
        f.nested_instances = given;
    } else if let Some(v) = p.get("nested_instances").filter(|v| !v.is_null()) {
        return Err(bad(c, format!("`nested_instances` is a list of nested instances, not {v}")));
    }
    if let Some(v) = p.get("nested_instance").filter(|v| !v.is_null()) {
        let mut v = v.clone();
        named_host(f, &mut v)?;
        if v.get("id").is_none() && v.get("guid").is_none() {
            let inst: crate::object::PartPlacement = serde_json::from_value(v).map_err(|e| field("nested_instance", e))?;
            f.nested_instances.push(inst);
            patches.instances_added += 1;
        } else {
            patches.instances_patched.push(patch_part(c, name, &mut f.nested_instances, &v, "nested_instance")?);
        }
    }
    match p.get("delete_nested_instance") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                patches.instances_deleted.push(take_part(c, name, &mut f.nested_instances, v, "nested_instance")?);
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_nested_instance` is a list of ids or GUIDs, not {v}"))),
    }
    match p.get("delete_nested") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                let gone = v.as_str().ok_or_else(|| bad(c, format!("`delete_nested` is a list of nested objects' names, not {v}")))?;
                let at = f.nested.iter().position(|n| n.name == gone).ok_or_else(|| bad(c, format!("it nests no object `{gone}`")))?;
                let users: Vec<String> =
                    f.nested_instances.iter().enumerate().filter(|(_, n)| n.object == gone).map(|(i, _)| (i + 1).to_string()).collect();
                if !users.is_empty() {
                    return Err(bad(c, format!("nested instances {} place `{gone}`; delete them first", users.join(", "))));
                }
                f.nested.remove(at);
                patches.nested_deleted.push(gone.to_string());
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_nested` is a list of nested objects' names, not {v}"))),
    }
    Ok(())
}

/// A reload keeps the project identity of a renamed shared parameter and any value a placed element holds for it.
pub(super) fn reload_parameter_names(m: &mut Model, name: &str, incoming: &crate::object::ObjectDefinition) -> Result<(), String> {
    let Some(old) = m.objects.get(name) else { return Ok(()) };
    let names = crate::object::reload::ReloadNames::between(old, incoming);
    m.library.rename_object_inputs(name, &names);
    if !names.checks_values() {
        return Ok(());
    }
    let held = |e: &Element| e.object_ref().is_some_and(|(f, _)| f == name) && e.params().is_some_and(|p| !p.is_empty());
    // Look up the users before mutating, so elements of other objects keep their revision stamps.
    let ids: Vec<_> = m.elements.iter().filter(|(_, e)| held(e)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(values) = m.elements.get_mut(id).and_then(Element::params_mut) {
            names.move_values(values).map_err(|e| format!("element {id}: {e}"))?;
        }
    }
    for e in crate::groups::member_elements_mut(m).filter(|e| held(e)) {
        if let Some(values) = e.params_mut() {
            names.move_values(values).map_err(|e| format!("group member of object `{name}`: {e}"))?;
        }
    }
    Ok(())
}

/// A project's objects: read one (`object {name}` alone costs no undo step), change one, make one
/// or take one away. The whole change is worked out and checked before the model is touched, so
/// reading and `dry_run` leave the project as they found it, and an object [`Model::check`] would
/// refuse is never put in it: every error it has comes back at once, its warnings with them.
/// Whether two objects differ at most in their parts' id numbers, which may change when an element comes in from another
/// file. Their GUIDs, which never change, are compared.
pub(super) fn same_but_ids(a: &crate::object::ObjectDefinition, b: &crate::object::ObjectDefinition) -> bool {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.contains_key("guid") {
                    map.remove("id");
                }
                map.values_mut().for_each(strip);
            }
            Value::Array(list) => list.iter_mut().for_each(strip),
            _ => {}
        }
    }
    fn without_ids(f: &crate::object::ObjectDefinition) -> Option<Value> {
        let mut v = serde_json::to_value(f).ok()?;
        strip(&mut v);
        Some(v)
    }
    a == b || without_ids(a).is_some_and(|x| without_ids(b) == Some(x))
}

pub(super) fn edit_definition(s: &mut Session, p: &Value) -> R {
    edit_definition_owned(s, p.clone())
}

pub(super) fn edit_definition_owned(s: &mut Session, mut p: Value) -> R {
    let c = "object";
    let overwrite = match p.get("overwrite") {
        None => None,
        Some(Value::String(v)) if matches!(v.as_str(), "no" | "version" | "version_and_values") => Some(v.clone()),
        Some(_) => return Err(bad(c, "`overwrite` must be no, version, or version_and_values")),
    };
    let definition = p.get_mut("definition").filter(|v| !v.is_null()).map(Value::take);
    let path = string(c, &p, "path")?;
    if path.is_some() && definition.is_some() {
        return Err(bad(c, "choose either `path` or `definition`"));
    }
    if overwrite.is_some() && path.is_none() && definition.is_none() {
        return Err(bad(c, "`overwrite` is only for loading an object with `path` or `definition`"));
    }
    // The answers to "Shared Object Already Loaded" (`shared_nested`), the caller's as `overwrite` is; `shared` is the object's
    // own option.
    let answers = shared_answers(c, p.get("shared_nested"))?;
    // From a file, or a definition as a file holds it: its fields under the name given, else its own, else the file's.
    if p["name"].is_null()
        && definition.is_none()
        && path.is_none()
        && let Some(id) = string(c, &p, "id")?
    {
        let key = s.model.library_key(&id)?.ok_or_else(|| bad(c, format!("unknown object {id}")))?;
        p["name"] = json!(key);
        if let Some(fields) = p.as_object_mut() {
            fields.remove("id");
        }
    }
    openarchistudio_oas::decode_fields(&mut p)?;
    let loaded = match (path, definition) {
        (Some(path), _) => {
            let path = PathBuf::from(path);
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
            if size >= MAX_FILE {
                return Err(bad(c, format!("{} is too large ({size} bytes)", path.display())));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            let loaded: Value =
                serde_json::from_str(&text).map_err(|e| bad(c, format!("{} has an invalid object definition: {e}", path.display())))?;
            let loaded = crate::files::decode_object(&path, loaded)?;
            let Value::Object(fields) = loaded else {
                return Err(bad(c, format!("{} must contain an object definition", path.display())));
            };
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let file = path.file_name().map(|s| s.to_string_lossy().into_owned());
            Some((fields, json!(stem), file))
        }
        // A command's own definition is read strictly, as any command's params are: a misspelled field is an error.
        (None, Some(definition)) => {
            let data = openarchistudio_oas::decode_inline(definition).map_err(|e| bad(c, e))?;
            let Value::Object(mut fields) = data else {
                return Err(bad(c, "`definition` must contain an object definition"));
            };
            let own = fields.remove("name");
            serde_json::from_value::<crate::object::ObjectDefinition>(Value::Object(fields.clone()))
                .map_err(|e| bad(c, format!("`definition`: {e}")))?;
            if let Some(own) = own {
                fields.insert("name".into(), own);
            }
            Some((fields, Value::Null, None))
        }
        (None, None) => None,
    };
    let loading = loaded.is_some();
    // What a file at `path` holds that isn't an object's: left out, as older files keep opening, and said in `warnings`.
    let mut left_out: Vec<String> = Vec::new();
    if let Some((mut fields, stem, file)) = loaded {
        let mut name = p.get("name").filter(|v| !v.is_null()).cloned().or_else(|| fields.remove("name")).unwrap_or(stem);
        if let Some(id) = fields.get("library_id").and_then(Value::as_str).filter(|x| !x.is_empty())
            && let Some((key, _)) = s.model.objects.iter().find(|(_, f)| f.library_id == id)
        {
            // A translated filename or label is not a request for a second definition.
            name = json!(key);
        }
        if !name.as_str().is_some_and(|n| !n.trim().is_empty()) {
            return Err(bad(c, "`name` must be a nonempty object name"));
        }
        // Only the object it holds: what a file says to rename or delete isn't for it to say.
        let mut object: Map<String, Value> = [
            "library_id",
            "library_source",
            "view_bindings",
            "localized_names",
            "category",
            "kind",
            "ifc",
            "parameters",
            "locals",
            "types",
            "forms",
            "symbols",
            "plan_points",
            "operation",
            "connectors",
            "adaptive",
            "planes",
            "lines",
            "dimensions",
            "nested",
            "nested_instances",
            "text_types",
            "line_styles",
            "line_patterns",
            "fill_patterns",
            "region_types",
        ]
        .into_iter()
        .filter_map(|k| fields.remove(k).map(|v| (k.to_string(), v)))
        .collect();
        // Keep file fields canonical until its replacement policy has built the incoming definition.
        for key in crate::object::OPTION_KEYS {
            if let Some(value) = fields.remove(key) {
                object.insert(key.into(), value);
            }
        }
        // The origin its instances were placed against is the project's record, kept as the project has it (O1).
        fields.remove("placed_origin");
        if let Some(file) = file {
            left_out = fields.keys().map(|k| format!("`{k}` in {file} is not an object field and was left out")).collect();
        }
        if let Some(policy) = &overwrite {
            let name =
                name.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(c, "`name` must be a nonempty object name"))?;
            if let Some(old) = s.model.objects.get(name) {
                let mut incoming =
                    if policy == "no" { old.clone() } else { serde_json::from_value(Value::Object(object)).map_err(|e| bad(c, e))? };
                // Export supplies a persistent ID for a local definition. Reading
                // its own unmodified source must not count as a new revision.
                if old.library_id.is_empty()
                    && s.model.library.guid(&LibKind::Object, name).is_some_and(|id| incoming.library_id == format!("project.{id}"))
                {
                    incoming.library_id.clear();
                }
                if policy == "no" || same_but_ids(&incoming, old) {
                    let (_, mut warnings) = old.problems(&|m| s.model.materials.contains_key(m));
                    warnings.extend(left_out);
                    let mut reply = object_reply(name, old, &warnings)?;
                    reply["overwritten"] = json!(false);
                    if flag(c, &p, "dry_run")? {
                        reply["dry_run"] = json!(true);
                        reply["ok"] = json!(true);
                        reply["changes"] = object_changes(Some(old), old, &Patches::default(), None);
                    }
                    return Ok(reply);
                }
                let reloaded = object_reload(incoming, old, policy == "version");
                object = serde_json::from_value(serde_json::to_value(reloaded).map_err(|e| bad(c, e))?).map_err(|e| bad(c, e))?;
            }
        }
        // A file holds the definition's names; translate only after applying its reload policy.
        if let Some(options) = crate::object::ObjectDefinition::options_from_fields(&mut object) {
            object.insert("options".into(), options);
        }
        for (field, command) in [("planes", "ref_planes"), ("lines", "ref_lines")] {
            if let Some(value) = object.remove(field) {
                object.insert(command.into(), value);
            }
        }
        object.insert("name".into(), name);
        // How a dimension that measures to nothing is dealt with is the caller's, not the file's.
        if let Some(v) = p.get("invalid_dimensions") {
            object.insert("invalid_dimensions".into(), v.clone());
        }
        // `dry_run` is the caller's, not the file's: a dry run of a file loads nothing.
        if let Some(dry) = p.get("dry_run") {
            object.insert("dry_run".into(), dry.clone());
        }
        p = Value::Object(object);
    }
    // The object to read, change or delete; without a name, the project's objects are listed.
    let name = string(c, &p, "name")?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    // Saved to a file an object of the project's is: the file `path` loads it back from.
    if let Some(file) = string(c, &p, "save")? {
        let name = name.ok_or_else(|| bad(c, "`name` is required to save an object"))?;
        let destination = std::path::Path::new(&file);
        if !crate::files::is_object(destination)
            && !destination.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(crate::files::PACKAGE))
        {
            return Err(bad(c, "save to an .oas or .oaslib file"));
        }
        if flag(c, &p, "dry_run")? {
            s.model.library_key(&name)?.ok_or_else(|| bad(c, format!("unknown object {name}")))?;
            return Ok(json!({"name": name, "dry_run": true, "ok": true, "path": file, "saved": false}));
        }
        return objects::export(s, &json!({"objects":[name],"path":file}));
    }
    let users = |m: &Model, name: &str| -> Vec<Id> {
        m.elements.iter().filter(|(_, e)| e.object_ref().is_some_and(|(f, _)| f == name)).map(|(id, _)| *id).collect()
    };
    let Some(name) = name else {
        if flag(c, &p, "delete")? || p.get("rename").is_some_and(|v| !v.is_null()) {
            return Err(bad(c, "`name` is required: the object's"));
        }
        let objects: Vec<Value> = s
            .model
            .objects
            .iter()
            .map(|(n, f)| {
                json!({"name": n, "id":f.library_id, "names":f.localized_names,"category": f.category, "space": f.space(), "scale_with_view": f.scale_with_view,
                    "text_upright": f.text_upright, "text_rotates": f.text_rotates, "variants": f.types.len(), "body": f.forms.len(),
                    "plan": f.symbols.len()})
            })
            .collect();
        return Ok(json!({"objects": objects}));
    };
    let dry = flag(c, &p, "dry_run")?;
    if flag(c, &p, "delete")? {
        if !s.model.objects.contains_key(&name) {
            return Err(bad(c, format!("there's no object `{name}`")));
        }
        let used = users(&s.model, &name);
        if !used.is_empty() {
            let ids: Vec<String> = used.iter().map(Id::to_string).collect();
            return Err(bad(c, format!("elements {} are of `{name}`; delete them first", ids.join(", "))));
        }
        if dry {
            let mut changes = object_changes(None, &Default::default(), &Patches::default(), None);
            changes["deleted"] = json!(true);
            return Ok(json!({"name": name, "dry_run": true, "ok": true, "warnings": [], "changes": changes}));
        }
        s.model_mut().objects.remove(&name);
        return Ok(json!({"deleted": name, "warnings": []}));
    }
    // Read it, which changes nothing and costs no undo step: what it is, each of its types' values
    // worked out, and what's worth knowing. `dry_run` reads it the same way and says it changed nothing.
    let keys = [
        "library_id",
        "library_source",
        "view_bindings",
        "localized_names",
        "category",
        "kind",
        "ifc",
        "parameters",
        "locals",
        "forms",
        "symbols",
        "plan_points",
        "operation",
        "connectors",
        "adaptive",
        "types",
        "rename",
        "form",
        "symbol",
        "delete_form",
        "delete_symbol",
        "parameter",
        "delete_parameter",
        "ref_planes",
        "ref_lines",
        "ref_plane",
        "ref_line",
        "delete_ref_plane",
        "delete_ref_line",
        "options",
        "dimensions",
        "dimension",
        "delete_dimension",
        "nested",
        "nested_instances",
        "nest",
        "nested_instance",
        "delete_nested",
        "delete_nested_instance",
        "text_types",
        "line_styles",
        "line_patterns",
        "fill_patterns",
        "region_types",
    ];
    // Its dimensions solved for a type, which changes nothing: where its planes go, and each dimension's lengths.
    if let Some(type_name) = string(c, &p, "solve")? {
        let f = s.model.objects.get(&name).ok_or_else(|| bad(c, format!("there's no object `{name}`")))?;
        let values = f.values(&type_name, &BTreeMap::new()).map_err(|e| bad(c, e))?;
        let flexed = f.flexed(&values).map_err(|e| bad(c, e))?;
        let planes: Vec<Value> = flexed
            .planes
            .iter()
            .filter(|q| !q.datum())
            .map(|q| {
                json!({"guid": q.guid, "id": q.id, "name": q.name, "offset": crate::view3d::dot(q.start, q.frame().z), "start": q.start, "end": q.end})
            })
            .collect();
        // Each form's ends and its sketch's lines, worked out for the type.
        let forms: Vec<Value> = flexed
            .forms
            .iter()
            .map(|x| {
                let listed = |lines: &[crate::object::sketch::FormLine]| -> Vec<Value> {
                    lines
                        .iter()
                        .filter_map(|l| {
                            let drawn = l.curve(&mut |e| crate::object::worth(e, &values)).ok()?;
                            Some(match drawn.curve {
                                crate::curves::Curve::Circle { centre, radius } => {
                                    json!({"guid": l.guid, "id": l.id, "centre": [centre.0, centre.1], "radius": radius})
                                }
                                c => {
                                    json!({"guid": l.guid, "id": l.id, "start": [c.start().0, c.start().1], "end": [c.end().0, c.end().1]})
                                }
                            })
                        })
                        .collect()
                };
                // Its sketch and a Blend's top in the host's axes; a sweep's profiles apart, each in its own plane's axes.
                let mut sketch = listed(&x.sketch);
                sketch.extend(listed(&x.top));
                let mut out = json!({"guid": x.guid, "id": x.id, "from": x.from, "to": x.to, "sketch": sketch});
                if let Some(sw) = &x.sweep {
                    let mut profiles = vec![listed(&sw.profile)];
                    if !sw.end.is_empty() {
                        profiles.push(listed(&sw.end));
                    }
                    out["profiles"] = json!(profiles);
                }
                out
            })
            .collect();
        // Each reference line where the type has it: turned and moved by its constraints (F7c).
        let lines: Vec<Value> = flexed.lines.iter().map(|l| json!({"guid": l.guid, "id": l.id, "start": l.start, "end": l.end})).collect();
        let lengths = f.measured(&values).map_err(|e| bad(c, e))?;
        let dims: Vec<Value> =
            f.dimensions.iter().zip(lengths).map(|(d, l)| json!({"guid": d.guid, "id": d.id, "label": d.label, "lengths": l})).collect();
        return Ok(json!({"name": name, "type": type_name, "planes": planes, "lines": lines, "forms": forms, "dimensions": dims}));
    }
    if !keys.iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        let name = s.model.library_key(&name)?.map(str::to_owned).unwrap_or(name);
        let f = s.model.objects.get(&name).ok_or_else(|| bad(c, format!("there's no object `{name}`")))?;
        let (_, warnings) = f.problems(&|m| s.model.materials.contains_key(m));
        let mut reply = object_reply(&name, f, &warnings)?;
        // What a file from before may hold and a change to it refuses until it is mended.
        let errors = f.unknown_names();
        if !errors.is_empty() {
            reply["errors"] = json!(errors);
        }
        if dry {
            reply["dry_run"] = json!(true);
            reply["ok"] = json!(true);
            reply["changes"] = object_changes(Some(f), f, &Patches::default(), None);
        }
        return Ok(reply);
    }
    let was = s.model.objects.get(&name).cloned();
    let mut f = if overwrite.is_some() { Default::default() } else { was.clone().unwrap_or_default() };
    let field = |key: &str, e: serde_json::Error| bad(c, format!("`{key}`: {e}"));
    let mut patches = Patches::default();
    if let Some(id) = string(c, &p, "library_id")? {
        if id.len() > 128 || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)) {
            return Err(bad(c, "invalid library_id"));
        }
        if was.as_ref().is_some_and(|old| !old.library_id.is_empty() && old.library_id != id)
            || s.model.objects.iter().any(|(key, other)| key != &name && (other.library_id == id || key == &id))
        {
            return Err(bad(c, "library_id already assigned to another object"));
        }
        f.library_id = id;
    }
    if let Some(value) = p.get("library_source") {
        let source: crate::object::LibrarySource = serde_json::from_value(value.clone()).map_err(|e| field("library_source", e))?;
        source.check().map_err(|e| bad(c, e))?;
        f.library_source = Some(source);
    }
    if let Some(value) = p.get("view_bindings") {
        f.view_bindings = serde_json::from_value(value.clone()).map_err(|e| field("view_bindings", e))?;
    }
    if let Some(names) = p.get("localized_names").filter(|v| !v.is_null()) {
        let names: BTreeMap<String, String> = serde_json::from_value(names.clone()).map_err(|e| field("localized_names", e))?;
        for (locale, label) in names {
            let label = label.trim();
            if locale.len() > 35
                || locale.is_empty()
                || !locale.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                || label.len() > 512
                || label.chars().any(char::is_control)
            {
                return Err(bad(c, "invalid localized library name"));
            }
            if label.is_empty() {
                f.localized_names.remove(&locale);
            } else {
                f.localized_names.insert(locale, label.to_owned());
            }
        }
    }
    if let Some(v) = p.get("category").filter(|v| !v.is_null()) {
        f.category = serde_json::from_value(v.clone()).map_err(|e| field("category", e))?;
    }
    if let Some(v) = p.get("parameters").filter(|v| !v.is_null()) {
        f.parameters = serde_json::from_value(v.clone()).map_err(|e| field("parameters", e))?;
    }
    if let Some(v) = p.get("locals").filter(|v| !v.is_null()) {
        f.locals = serde_json::from_value(v.clone()).map_err(|e| field("locals", e))?;
    }
    // One parameter edited, renamed or switched between type and instance, and parameters taken away.
    if let Some(v) = p.get("parameter").filter(|v| !v.is_null()) {
        patch_parameter(c, &name, &mut f, &s.model, v, &mut patches)?;
    }
    match p.get("delete_parameter") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                delete_parameter(c, &name, &mut f, &s.model, v, &mut patches)?;
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_parameter` is a list of parameters' names, not {v}"))),
    }
    // The names elements hold something else under, whichever way a parameter came by its name.
    if ["parameters", "parameter"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null())) {
        if let Some(q) = f.parameters.iter().find(|q| paint::reserved(&q.name)) {
            return Err(bad(c, format!("parameter `{}`: an element holds its paint under that name; name it otherwise", q.name)));
        }
        if let Some(q) = f.parameters.iter().find(|q| massing::reserved(&q.name)) {
            return Err(bad(c, format!("parameter `{}`: a component holds nothing of a mass under that name; name it otherwise", q.name)));
        }
        if let Some(q) = f.parameters.iter().find(|q| phasing::reserved(&q.name)) {
            return Err(bad(
                c,
                format!("parameter `{}`: a component holds its phase and its design option under that name; name it otherwise", q.name),
            ));
        }
    }
    if let Some(v) = p.get("adaptive") {
        f.adaptive = serde_json::from_value(v.clone()).map_err(|e| field("adaptive", e))?;
    }
    // Its reference planes and lines, before the forms that may be drawn on them: whole lists replaced (the datums, pinned,
    // stay first and as they are) or one patched by its id or GUID.
    if let Some(v) = p.get("ref_planes").filter(|v| !v.is_null()) {
        let given: Vec<crate::object::RefPlane> = serde_json::from_value(v.clone()).map_err(|e| field("ref_planes", e))?;
        let mut own = Vec::new();
        for plane in given {
            if !plane.datum() {
                own.push(plane);
            } else if !plane.as_datum() {
                return Err(bad(c, format!("`ref_planes`: {} is a datum, pinned: it can't be moved or changed", plane.name)));
            }
        }
        crate::library::keep_parts(f.planes.get_mut(3..).unwrap_or_default(), &mut own);
        patches.planes_replaced = own.len();
        f.planes.truncate(3);
        f.planes.extend(own);
    }
    if let Some(v) = p.get("ref_plane").filter(|v| !v.is_null()) {
        not_datum(c, v.get("guid").or_else(|| v.get("id")))?;
        patches.planes_patched.push(patch_part(c, &name, f.planes.get_mut(3..).unwrap_or_default(), v, "ref_plane")?);
    }
    if let Some(v) = p.get("ref_lines").filter(|v| !v.is_null()) {
        let mut lines: Vec<crate::object::RefLine> = serde_json::from_value(v.clone()).map_err(|e| field("ref_lines", e))?;
        crate::library::keep_parts(&mut f.lines, &mut lines);
        patches.lines_replaced = lines.len();
        f.lines = lines;
    }
    if let Some(v) = p.get("ref_line").filter(|v| !v.is_null()) {
        patches.lines_patched.push(patch_part(c, &name, &mut f.lines, v, "ref_line")?);
    }
    // The forms as they were: a sketch line a form no longer has takes its dimensions with it (F7b).
    let forms_were = f.forms.clone();
    if let Some(v) = p.get("forms").filter(|v| !v.is_null()) {
        let mut forms: Vec<crate::object::Form> = serde_json::from_value(v.clone()).map_err(|e| field("forms", e))?;
        crate::library::keep_parts(&mut f.forms, &mut forms);
        f.forms.iter().zip(forms.iter_mut()).for_each(|(o, n)| n.keep_lines(o));
        patches.forms_replaced = forms.len();
        f.forms = forms;
    }
    // Its own text types, the whole map replaced: what its texts and labels are lettered in.
    if let Some(v) = p.get("text_types").filter(|v| !v.is_null()) {
        f.text_types = serde_json::from_value(v.clone()).map_err(|e| field("text_types", e))?;
    }
    // Its own line styles, line patterns, fill patterns and filled region types, each map replaced whole.
    if let Some(v) = p.get("line_styles").filter(|v| !v.is_null()) {
        f.line_styles = serde_json::from_value(v.clone()).map_err(|e| field("line_styles", e))?;
    }
    if let Some(v) = p.get("line_patterns").filter(|v| !v.is_null()) {
        f.line_patterns = serde_json::from_value(v.clone()).map_err(|e| field("line_patterns", e))?;
    }
    if let Some(v) = p.get("fill_patterns").filter(|v| !v.is_null()) {
        f.fill_patterns = serde_json::from_value(v.clone()).map_err(|e| field("fill_patterns", e))?;
    }
    if let Some(v) = p.get("region_types").filter(|v| !v.is_null()) {
        f.region_types = serde_json::from_value(v.clone()).map_err(|e| field("region_types", e))?;
    }
    if let Some(v) = p.get("plan_points").filter(|v| !v.is_null()) {
        f.plan_points = serde_json::from_value(v.clone()).map_err(|e| field("plan_points", e))?;
    }
    if let Some(v) = p.get("symbols").filter(|v| !v.is_null()) {
        let mut symbols: Vec<crate::object::Symbol> = serde_json::from_value(v.clone()).map_err(|e| field("symbols", e))?;
        crate::library::keep_parts(&mut f.symbols, &mut symbols);
        patches.symbols_replaced = symbols.len();
        f.symbols = symbols;
        // A label with parts says them as its `value`, for a build from before parts.
        f.settle_labels();
    }
    // One form or one symbol of the object, patched by its `id` or its `guid`: its fields merged over
    // what that one holds, a `null` taking one away, its place and its id and GUID kept. Whole lists,
    // `forms` and `symbols`, replace as they always have; these only touch the one they name.
    if let Some(v) = p.get("form").filter(|v| !v.is_null()) {
        let before = f.forms.clone();
        let id = patch_part(c, &name, &mut f.forms, v, "form")?;
        // Its sketch's lines given again (its corners, its axis) keep their ids and GUIDs by place.
        if let (Some(old), Some(new)) = (before.iter().find(|x| x.id == id), f.forms.iter_mut().find(|x| x.id == id)) {
            new.keep_lines(old);
        }
        patches.forms_patched.push(id);
    }
    if let Some(v) = p.get("symbol").filter(|v| !v.is_null()) {
        patches.symbols_patched.push(patch_part(c, &name, &mut f.symbols, v, "symbol")?);
    }
    patches.dimensions_dropped += f.forget_lines_gone(&forms_were);
    if let Some(list) = p.get("delete_form").and_then(Value::as_array) {
        for v in list {
            let at = part_at(c, &mut f.forms, v, "form", &name)?;
            let gone = f.forms.remove(at);
            // The dimensions measuring to it lose it, as Revit's do; a pivot pinned to its sketch goes (F7d).
            if !gone.guid.is_nil() {
                patches.dimensions_dropped += f.forget_reference(gone.guid);
                f.forget_pivots(gone.guid);
            }
            patches.forms_deleted.push(gone.id);
        }
    }
    // Its dimensions: the whole list replaced, one patched by its id or GUID (one given neither is added), some taken away.
    // A reporting parameter is one dimension's: a label that makes it two is refused, while one a file brings stays (it
    // warns, `reported_twice`).
    let twice_before = f.reported_twice();
    if let Some(v) = p.get("dimensions").filter(|v| !v.is_null()) {
        let mut dims: Vec<crate::object::ObjectDimension> = serde_json::from_value(v.clone()).map_err(|e| field("dimensions", e))?;
        crate::library::keep_parts(&mut f.dimensions, &mut dims);
        patches.dimensions_replaced = dims.len();
        f.dimensions = dims;
    }
    if let Some(v) = p.get("dimension").filter(|v| !v.is_null()) {
        if v.get("id").is_none() && v.get("guid").is_none() {
            let d: crate::object::ObjectDimension = serde_json::from_value(v.clone()).map_err(|e| field("dimension", e))?;
            f.dimensions.push(d);
        } else {
            patches.dimensions_patched.push(patch_part(c, &name, &mut f.dimensions, v, "dimension")?);
        }
    }
    if !loading {
        for (label, dims) in f.reported_twice() {
            let was = twice_before.iter().find(|(l, _)| *l == label).map_or(1, |(_, d)| d.len());
            if dims.len() > was {
                let (first, last) = (dims.first().map_or(0, |k| k + 1), dims.last().map_or(0, |k| k + 1));
                return Err(bad(
                    c,
                    format!("dimension {last}: dimension {first} reports `{label}` already; a reporting parameter is one dimension's"),
                ));
            }
        }
    }
    match p.get("delete_dimension") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for v in list {
                patches.dimensions_deleted.push(take_part(c, &name, &mut f.dimensions, v, "dimension")?);
            }
        }
        Some(v) => return Err(bad(c, format!("`delete_dimension` is a list of ids or GUIDs, not {v}"))),
    }
    if let Some(list) = p.get("delete_symbol").and_then(Value::as_array) {
        for v in list {
            patches.symbols_deleted.push(take_part(c, &name, &mut f.symbols, v, "symbol")?);
        }
    }
    // Its nested objects and instances, before the planes go, so one command can move an instance off a plane first.
    nested_edits(c, &name, &mut f, &p, &mut patches)?;
    // A plane or a line taken away, refused while a form or a line is drawn on it; after the forms, so one command can move
    // them off it first.
    for (key, planes) in [("delete_ref_line", false), ("delete_ref_plane", true)] {
        match p.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                for v in list {
                    let gone = if planes {
                        not_datum(c, Some(v))?;
                        let at = part_at(c, f.planes.get_mut(3..).unwrap_or_default(), v, "ref_plane", &name)? + 3;
                        let gone = f.planes.remove(at).guid;
                        // The dimensions measuring to it lose it, as Revit's do.
                        patches.dimensions_dropped += f.forget_reference(gone);
                        gone
                    } else {
                        let at = part_at(c, &mut f.lines, v, "ref_line", &name)?;
                        f.lines.remove(at).guid
                    };
                    // A pivot pinned to it, or measured from it, goes with it (F7d).
                    f.forget_pivots(gone);
                    let what = if planes { "plane" } else { "line" };
                    let on = f.hosted_on(gone);
                    if !on.is_empty() {
                        return Err(bad(c, format!("{what} {} hosts {}; move them to another plane first", shown(v), on.join(", "))));
                    }
                    if planes {
                        patches.planes_deleted.push(shown(v));
                    } else {
                        patches.lines_deleted.push(shown(v));
                    }
                }
            }
            Some(v) => return Err(bad(c, format!("`{key}` is a list of ids or GUIDs, not {v}"))),
        }
    }
    // Hosts named by id are given by GUID; which plane defines the origin in each direction settled.
    f.resolve_hosts();
    f.settle_planes();
    // A dimension that measures to what the object hasn't: refused, unless the caller says to delete it (T14's Delete
    // Dimension(s)); a reload can't leave one behind unasked.
    let dangling = f.dangling_dimensions();
    if !dangling.is_empty() {
        match string(c, &p, "invalid_dimensions")?.as_deref() {
            Some("delete") => {
                for i in dangling.iter().rev() {
                    f.dimensions.remove(*i);
                }
                patches.dimensions_dropped += dangling.len();
            }
            None => {
                let named: Vec<String> = dangling.iter().map(|i| (i + 1).to_string()).collect();
                return Err(bad(
                    c,
                    format!(
                        "dimension {} {}: delete them (`invalid_dimensions`: \"delete\") or give the object back what they measure",
                        named.join(", "),
                        crate::object::constraints::INVALID_DIMENSIONS
                    ),
                ));
            }
            Some(other) => return Err(bad(c, format!("`invalid_dimensions` is \"delete\", not `{other}`"))),
        }
    }
    if let Some(v) = p.get("connectors").filter(|v| !v.is_null()) {
        let mut connectors: Vec<crate::object::Connector> = serde_json::from_value(v.clone()).map_err(|e| field("connectors", e))?;
        crate::library::keep_parts(&mut f.connectors, &mut connectors);
        f.connectors = connectors;
    }
    if let Some(op) = string(c, &p, "operation")? {
        f.operation = operation(c, &op)?;
    }
    // Which fixture or fitting it is; an empty one takes it away. `ObjectDefinition::check` says the kinds its category has.
    if let Some(kind) = string(c, &p, "kind")? {
        let kind = kind.trim();
        f.kind = (!kind.is_empty()).then(|| kind.to_string());
    }
    // The IFC class its components go out as, written as IFC writes it; `null` forgets it.
    match p.get("ifc") {
        None => {}
        Some(Value::Null) => f.ifc = None,
        Some(v) => {
            let class: crate::object::IfcClass = serde_json::from_value(v.clone()).map_err(|e| field("ifc", e))?;
            f.ifc = Some(class.written());
        }
    }
    // Its options, each given merged over what it holds; `null` takes one back to its default.
    if let Some(v) = p.get("options").filter(|v| !v.is_null()) {
        f.merge_options(v).map_err(|e| bad(c, e))?;
    }
    if let Some(v) = p.get("types").filter(|v| !v.is_null()) {
        // Loading a complete object initializes every saved value, including its locked ones.
        if !loading
            && let Some(old) = &was
            && let Some(types) = v.as_object()
        {
            for (variant, set) in types {
                if let Some(edits) = set.as_object() {
                    old.check_input_edits(variant, &BTreeMap::new(), edits).map_err(|why| bad(c, why))?;
                }
            }
        }
        let mut types = serde_json::to_value(&f.types).map_err(|e| bad(c, e))?;
        merge(&mut types, v);
        f.types = serde_json::from_value(types).map_err(|e| field("types", e))?;
    }
    // Renaming, checked before the model is touched: onto a name another object has, refused.
    let rename = match string(c, &p, "rename")? {
        Some(to) => {
            let to = to.trim().to_string();
            if to.is_empty() {
                return Err(bad(c, "`rename` needs a name"));
            }
            if to != name && s.model.objects.contains_key(&to) {
                return Err(bad(c, format!("there's an object `{to}` already")));
            }
            Some(to)
        }
        None => None,
    };
    let to = rename.clone().unwrap_or_else(|| name.clone());
    // Every error of what it comes to, each addressed to what has it, and every warning of it.
    let (errors, mut warnings) = f.problems(&|m| s.model.materials.contains_key(m));
    warnings.extend(left_out);
    if !errors.is_empty() {
        // What it's worth knowing comes with what stops it: an author fixes both at once, and a
        // warning never hides behind the error that came first.
        let mut said: Vec<String> = errors.iter().map(|e| format!("object `{to}`: {e}")).collect();
        said.extend(warnings.iter().map(|w| format!("object `{to}`: warning: {w}")));
        return Err(said.join("\n"));
    }
    // An object loaded into the project (or given its nested objects) brings its shared nested objects: one the project hasn't is added, one it has
    // otherwise is kept or overwritten as `shared` answers (kept unasked). Every object of the project that nests a shared
    // object changed then takes the same definition of it.
    let mut shared_takes: Vec<(String, crate::object::ObjectDefinition)> = Vec::new();
    let bringing = ["nested", "nest"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
    if loading || bringing {
        let project = &s.model.objects;
        let has = |n: &str| if n == to { None } else { project.get(n).cloned() };
        let (takes, asked) = crate::object::nested::try_reconcile_shared(&mut f, &to, &has, &answers).map_err(|e| bad(c, e))?;
        shared_takes = takes;
        patches.shared_asked.extend(asked);
    }
    if f.shared {
        shared_takes.push((to.clone(), f.clone()));
    }
    // What it carries that its symbols use comes into the project (`object/styles.rs`), the shared objects it brings with it;
    // the project's of the same name is kept, a warning where the object's differs.
    let mut style_warnings = Vec::new();
    let install = |m: &mut Model, said: &mut Vec<String>| -> Result<(), String> {
        if overwrite.is_some() {
            reload_parameter_names(m, &to, &f)?;
        }
        let brought: Vec<&crate::object::ObjectDefinition> =
            std::iter::once(&f).chain(shared_takes.iter().filter(|(n, _)| *n != to).map(|(_, d)| d)).collect();
        *said = crate::object::styles::bring_in(m, &to, &brought);
        m.objects.insert(to.clone(), f.clone());
        for (shared, definition) in &shared_takes {
            if *shared != to {
                reload_parameter_names(m, shared, definition)?;
                m.objects.insert(shared.clone(), definition.clone());
            }
            for object in m.objects.values_mut() {
                object.try_replace_shared(shared, definition)?;
            }
        }
        Ok(())
    };
    if dry {
        let shared_replacement =
            (loading || bringing) && shared_takes.iter().any(|(n, def)| s.model.objects.get(n).is_some_and(|was| was != def));
        if overwrite.is_some() || shared_replacement {
            let mut preview = (*s.model).clone();
            install(&mut preview, &mut Vec::new()).map_err(|e| bad(c, e))?;
            preview.sync_library();
            preview.check().map_err(|e| bad(c, e))?;
        }
        // What loading it would say of its styles, worked out on the project's styles alone.
        let mut styles = Model::new("");
        (styles.line_styles, styles.line_patterns, styles.fill_patterns, styles.region_types) =
            (s.model.line_styles.clone(), s.model.line_patterns.clone(), s.model.fill_patterns.clone(), s.model.region_types.clone());
        let brought: Vec<&crate::object::ObjectDefinition> =
            std::iter::once(&f).chain(shared_takes.iter().filter(|(n, _)| *n != to).map(|(_, d)| d)).collect();
        warnings.extend(crate::object::styles::bring_in(&mut styles, &to, &brought));
        let mut reply = object_reply(&to, &f, &warnings)?;
        reply["dry_run"] = json!(true);
        reply["ok"] = json!(true);
        reply["changes"] = object_changes(was.as_ref(), &f, &patches, rename.as_deref());
        reply["shared_conflicts"] = json!(patches.shared_asked);
        return Ok(reply);
    }
    let m = s.model_mut();
    for (from, to) in &patches.params_renamed {
        m.library.renamed(&LibKind::ObjectInput, &format!("{name}: {from}"), &format!("{name}: {to}"));
    }
    for op in &patches.component_ops {
        op.apply(m);
    }
    if let Some(to) = rename {
        m.objects.remove(&name);
        m.library.object_renamed(&name, &to);
        for e in m.elements.values_mut() {
            if let Some(f) = e.object_mut()
                && *f == name
            {
                f.clone_from(&to);
            }
        }
    }
    install(m, &mut style_warnings).map_err(|e| bad(c, e))?;
    warnings.extend(style_warnings);
    Ok(
        json!({"name": to, "object": crate::files::object_source(&to, &f)?, "options": f.options_json(), "warnings": warnings, "deleted_dimensions": patches.dimensions_dropped,
        "shared_conflicts": patches.shared_asked, "shared_loaded": shared_takes.iter().map(|(n, _)| n).collect::<Vec<_>>()}),
    )
}

pub(super) fn object_reply(name: &str, f: &crate::object::ObjectDefinition, warnings: &[String]) -> R {
    let values = f
        .types
        .keys()
        .filter_map(|t| f.values_in(t, &BTreeMap::new(), crate::object::DEFAULT_WALL).ok().map(|v| (t.clone(), v)))
        .map(|(t, v)| (t, Value::Object(v.iter().map(|(k, v)| (k.clone(), val(v))).collect())))
        .collect::<Map<String, Value>>();
    Ok(
        json!({"name": name, "object": crate::files::object_source(name, f)?, "space": f.space(), "options": f.options_json(), "values": Value::Object(values),
        "warnings": warnings}),
    )
}

/// A parameter's value worked out, as JSON: a number, or a material's name.
pub(super) fn val(v: &crate::object::Val) -> Value {
    match v {
        crate::object::Val::Number(x) => json!(x),
        crate::object::Val::Text(t) => json!(t),
    }
}

/// An object's parameters by name, for what `dry_run` says changed.
pub(super) fn by_name(f: &crate::object::ObjectDefinition) -> BTreeMap<&str, &crate::object::Parameter> {
    f.parameters.iter().map(|q| (q.name.as_str(), q)).collect()
}

/// What a change comes to, worked out but not made: the parameters and types added, taken away and
/// changed; the forms and symbols the lists were replaced with, and those patched or deleted by
/// their id; and the new name, if the change renames the object.
pub(super) fn object_changes(
    was: Option<&crate::object::ObjectDefinition>,
    now: &crate::object::ObjectDefinition,
    patches: &Patches,
    rename: Option<&str>,
) -> Value {
    let (was_p, now_p) = (was.map(by_name).unwrap_or_default(), by_name(now));
    let words = |names: Vec<&str>| names.into_iter().map(str::to_string).collect::<Vec<_>>();
    let parameters = json!({
        "added": words(now_p.keys().copied().filter(|k| !was_p.contains_key(k)).collect()),
        "removed": words(was_p.keys().copied().filter(|k| !now_p.contains_key(k)).collect()),
        "changed": words(now_p.iter().filter(|(k, v)| was_p.get(*k).is_some_and(|w| w != *v)).map(|(k, _)| *k).collect()),
    });
    let types = json!({
        "added": now.types.keys().filter(|k| was.is_none_or(|w| !w.types.contains_key(*k))).cloned().collect::<Vec<_>>(),
        "removed": was.into_iter().flat_map(|w| w.types.keys().filter(|k| !now.types.contains_key(*k))).cloned().collect::<Vec<_>>(),
        "changed": now.types.iter().filter(|(k, v)| was.is_some_and(|w| w.types.get(*k).is_some_and(|o| o != *v))).map(|(k, _)| k.clone())
            .collect::<Vec<_>>(),
    });
    json!({
        "parameters": parameters,
        "types": types,
        "forms": {"replaced": patches.forms_replaced, "patched": patches.forms_patched, "deleted": patches.forms_deleted},
        "symbols": {"replaced": patches.symbols_replaced, "patched": patches.symbols_patched, "deleted": patches.symbols_deleted},
        "ref_planes": {"replaced": patches.planes_replaced, "patched": patches.planes_patched, "deleted": patches.planes_deleted},
        "ref_lines": {"replaced": patches.lines_replaced, "patched": patches.lines_patched, "deleted": patches.lines_deleted},
        "dimensions": {"replaced": patches.dimensions_replaced, "patched": patches.dimensions_patched, "deleted": patches.dimensions_deleted, "dropped": patches.dimensions_dropped},
        "rename": rename,
        "parameters_renamed": patches.params_renamed.iter().map(|(a, b)| json!({"from": a, "to": b})).collect::<Vec<_>>(),
        "component_values_changed": patches.component_ops.len(),
        "options": now.options_changed(was),
        "nested": {"loaded": patches.nested_loaded, "deleted": patches.nested_deleted},
        "nested_instances": {"replaced": patches.instances_replaced, "patched": patches.instances_patched,
            "added": patches.instances_added, "deleted": patches.instances_deleted},
        "deleted": false,
    })
}

/// One form or one symbol of the object, patched by its `id` or `guid`: the fields it's given are
/// merged over what that one holds, a `null` takes one away, and its place, its id and its GUID stay
/// as they are. `what` says which it is, for the messages: `form`, or `symbol`.
pub(super) fn patch_part<T>(c: &str, object: &str, parts: &mut [T], patch: &Value, what: &str) -> Result<Id, String>
where
    T: crate::library::HasPart + serde::Serialize + serde::de::DeserializeOwned,
{
    let Value::Object(map) = patch else {
        return Err(bad(c, format!("`{what}` must be {{id | guid, …the {what}'s fields}}, not {patch}")));
    };
    let key = map
        .get("id")
        .or_else(|| map.get("guid"))
        .filter(|v| !v.is_null())
        .ok_or_else(|| bad(c, format!("`{what}` needs the {what}'s `id` or `guid`")))?;
    let at = part_at(c, parts, key, what, object)?;
    let mut whole = serde_json::to_value(&parts[at]).map_err(|e| bad(c, e))?;
    let mut patch = patch.clone();
    if let Some(map) = patch.as_object_mut() {
        map.remove("id");
        map.remove("guid");
    }
    // A form given the `plane` shorthand is drawn on that datum, whatever host it had.
    if patch.get("plane").is_some_and(|v| !v.is_null())
        && let Some(map) = whole.as_object_mut()
    {
        map.remove("host");
    }
    // A form's sketch given again, in whole or by a shorthand (its `profile`, `circle` or `axis`): what it replaces goes.
    if let Some(Value::Array(lines)) = whole.get_mut("sketch") {
        let given = |k: &str| patch.get(k).is_some();
        let (all, profile, axis) = (given("sketch"), given("profile") || given("circle"), given("axis"));
        lines.retain(|l| {
            let is_axis = l.get("axis").and_then(Value::as_bool) == Some(true);
            !(all || (is_axis && axis) || (!is_axis && profile))
        });
    }
    // A lettering patch from Properties or the object command normally supplies just the new
    // string. Preserve the unchanged letters' styles, including ranges after a changed word.
    let text = if what == "form" { "inscription" } else { "text" };
    if matches!(what, "symbol" | "form")
        && patch[text].get("runs").is_none()
        && let (Some(old), Some(new), Some(runs)) = (whole[text]["value"].as_str(), patch[text]["value"].as_str(), whole[text].get("runs"))
        && old != new
        && new.chars().take(crate::model::MAX_TEXT + 1).count() <= crate::model::MAX_TEXT
    {
        let runs: Vec<crate::text::Run> = serde_json::from_value(runs.clone()).map_err(|e| bad(c, e))?;
        patch[text]["runs"] = json!(crate::text::remap(old, new, &runs));
    }
    merge(&mut whole, &patch);
    parts[at] = serde_json::from_value(whole).map_err(|e| bad(c, format!("{what} {} of object \"{object}\": {e}", shown(key))))?;
    let (id, _) = parts[at].ident();
    Ok(*id)
}

/// One form or one symbol of the object taken away, by its `id` or `guid`; the others keep their
/// places, their ids and their GUIDs.
pub(super) fn take_part<T>(c: &str, object: &str, parts: &mut Vec<T>, key: &Value, what: &str) -> Result<Id, String>
where
    T: crate::library::HasPart,
{
    let at = part_at(c, parts, key, what, object)?;
    let mut gone = parts.remove(at);
    let (id, _) = gone.ident();
    Ok(*id)
}

/// The place in `parts` of the one `key` names, by its id or its GUID.
pub(super) fn part_at<T: crate::library::HasPart>(
    c: &str,
    parts: &mut [T],
    key: &Value,
    what: &str,
    object: &str,
) -> Result<usize, String> {
    let wanted = serde_json::from_value::<Guid>(key.clone()).ok().filter(|g| !g.is_nil());
    let Some(wanted) = wanted else {
        return Err(bad(c, format!("`{what}` needs the {what}'s `id` or `guid`, not {key}")));
    };
    parts
        .iter_mut()
        .position(|part| {
            let (id, guid) = part.ident();
            *guid == wanted || wanted.pending() == Some(*id)
        })
        .ok_or_else(|| bad(c, format!("{what} {} is not of object \"{object}\"", shown(key))))
}

/// Refused where `key` names one of the datums every object holds, which are pinned.
pub(super) fn not_datum(c: &str, key: Option<&Value>) -> Result<(), String> {
    let g = key.and_then(|k| serde_json::from_value::<Guid>(k.clone()).ok());
    match crate::object::datums().into_iter().find(|d| Some(d.guid) == g) {
        Some(d) => Err(bad(c, format!("{} is a datum, pinned: it can't be moved, changed or deleted", d.name))),
        None => Ok(()),
    }
}

/// What a form or a symbol was named by, in a message: the id, or the GUID, as it was given.
pub(super) fn shown(key: &Value) -> String {
    match key {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

pub(super) fn symbol_set(s: &mut Session, p: &Value) -> R {
    use crate::symbol_set::{Names, SETS, canonical_set};
    let c = "symbol_set";
    let set = string(c, p, "set")?.ok_or_else(|| bad(c, format!("`set` is required: {}", SETS.join(", "))))?;
    let Some(canonical) = canonical_set(&set) else {
        return Err(bad(c, format!("no symbol set `{set}`: there is {}", SETS.join(", "))));
    };
    let names = match string(c, p, "names")? {
        Some(code) => Names::from_code(&code).ok_or_else(|| bad(c, format!("`names` is en, nl or fr, not `{code}`")))?,
        None => Names::of(s.model.language),
    };
    let m = s.model_mut();
    let (mut loaded, mut kept) = (Vec::new(), Vec::new());
    for (name, object) in crate::symbol_set::objects(canonical, names) {
        if m.objects.contains_key(&name) {
            kept.push(name);
        } else {
            m.objects.insert(name.clone(), object);
            loaded.push(name);
        }
    }
    Ok(json!({"set": set, "loaded": loaded, "kept": kept}))
}

/// The project's pictures, each its name and its size in pixels.
pub(super) fn images(m: &Model) -> Value {
    Value::Object(m.images.iter().map(|(id, p)| (id.clone(), json!({"name": p.name(), "size": [p.size().0, p.size().1]}))).collect())
}

/// A shared parameters file at `path` (`shared_parameters.rs`): read and listed, made, given a group or a parameter, a parameter
/// of it added to an object, or an object's shared parameters written to it. Only adding one to an object changes the project.
pub(super) fn shared_parameters(s: &mut Session, p: &Value) -> R {
    use crate::shared_parameters::{Definition, SharedFile};
    let c = "shared_parameters";
    const KEYS: &[&str] = &[
        "path",
        "action",
        "group",
        "name",
        "guid",
        "kind",
        "of",
        "description",
        "visible",
        "modifiable",
        "object",
        "instance",
        "under",
        "replace",
    ];
    only(c, p, KEYS)?;
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required: the shared parameters file"))?);
    let action = string(c, p, "action")?.unwrap_or_else(|| "list".into());
    let read = |path: &Path| SharedFile::read(path).map_err(|e| bad(c, e));
    let guid_param = || -> Result<Option<Guid>, String> {
        match string(c, p, "guid")? {
            None => Ok(None),
            Some(g) => Guid::parse(&g)
                .filter(|g| g.pending().is_none() && !g.is_nil())
                .map(Some)
                .ok_or_else(|| bad(c, format!("`guid` is a GUID, xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx, not `{g}`"))),
        }
    };
    let category = || -> Result<Option<crate::object::Category>, String> {
        match p.get("of") {
            v if absent(v) => Ok(None),
            Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|_| bad(c, format!("`of` is an object category, not {v}"))),
            None => Ok(None),
        }
    };
    // Which objects of the project share each GUID.
    let holders = |m: &Model, g: Guid| -> Vec<String> {
        m.objects.iter().filter(|(_, f)| f.parameters.iter().any(|q| q.shared == Some(g))).map(|(n, _)| n.clone()).collect()
    };
    match action.as_str() {
        "list" => {
            let file = read(&path)?;
            let groups: Vec<Value> = file
                .groups
                .iter()
                .map(|g| {
                    let parameters: Vec<Value> = file
                        .parameters
                        .iter()
                        .filter(|q| q.group == g.id)
                        .map(|q| {
                            let mut v = json!({"guid": q.guid, "name": q.name, "kind": q.kind,
                                "description": q.description, "visible": q.visible, "modifiable": q.modifiable,
                                "objects": holders(&s.model, q.guid)});
                            if let Some(of) = q.of {
                                v["of"] = json!(of);
                            }
                            v
                        })
                        .collect();
                    json!({"id": g.id, "name": g.name, "parameters": parameters})
                })
                .collect();
            Ok(json!({"path": path, "version": file.oasshared, "groups": groups}))
        }
        "create" => {
            if path.exists() && !flag(c, p, "replace")? {
                return Err(bad(c, format!("{} is there already: `replace` it, or add to it", path.display())));
            }
            SharedFile::default().write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"created": path}))
        }
        "add_group" => {
            let group = string(c, p, "group")?.ok_or_else(|| bad(c, "`group` is required: the new group's name"))?;
            let mut file = read(&path)?;
            let id = file.add_group(&group).map_err(|e| bad(c, e))?;
            file.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"group": group, "id": id, "path": path}))
        }
        "add" => {
            let group = string(c, p, "group")?.ok_or_else(|| bad(c, "`group` is required: the file's group it goes in"))?;
            let name = string(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: the parameter's"))?;
            let kind: crate::object::Kind = match p.get("kind") {
                v if absent(v) => return Err(bad(c, "`kind` is required: what the parameter holds")),
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`kind` is none OpenArchiStudio has: {v}")))?,
                None => return Err(bad(c, "`kind` is required")),
            };
            let of = category()?;
            if of.is_some() && kind != crate::object::Kind::ObjectVariant {
                return Err(bad(c, "`of` is for a variant parameter; leave it out"));
            }
            let description = string(c, p, "description")?.unwrap_or_default();
            let flag_or = |key: &str| match p.get(key) {
                v if absent(v) => Ok(true),
                Some(Value::Bool(b)) => Ok(*b),
                Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
                None => Ok(true),
            };
            let (visible, modifiable) = (flag_or("visible")?, flag_or("modifiable")?);
            let guid = guid_param()?.unwrap_or_else(Guid::new);
            let mut file = read(&path)?;
            let g = file
                .group(&group)
                .map(|g| g.id)
                .ok_or_else(|| bad(c, format!("the file has no group `{group}`: make it with `add_group`")))?;
            let def = Definition { guid, name: name.clone(), kind, of, group: g, visible, description, modifiable };
            file.add(def).map_err(|e| bad(c, e))?;
            file.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"name": name, "guid": guid, "group": group, "kind": kind, "path": path}))
        }
        "load" => {
            let to = selected_object(c, &s.model, p)?.ok_or_else(|| bad(c, "`object` is required"))?;
            let guid = guid_param()?;
            let name = string(c, p, "name")?;
            let instance = flag(c, p, "instance")?;
            let under = match p.get("under") {
                v if absent(v) => None,
                Some(v) => Some(v.as_str().and_then(crate::object::Under::read).filter(|u| u.check("").is_ok()).ok_or_else(|| {
                    let groups: Vec<&str> = crate::object::Group::ALL.iter().map(|g| g.key()).collect();
                    bad(c, format!("`under` is one of {}, or a heading of its own on one line, not {v}", groups.join(", ")))
                })?),
                None => None,
            };
            let of = category()?;
            let file = read(&path)?;
            let def = match (guid, &name) {
                (Some(g), _) => {
                    file.parameters.iter().find(|q| q.guid == g).ok_or_else(|| bad(c, format!("the file has no parameter {g}")))?
                }
                (None, Some(n)) => {
                    file.parameters.iter().find(|q| q.name == *n).ok_or_else(|| bad(c, format!("the file has no parameter `{n}`")))?
                }
                (None, None) => return Err(bad(c, "`name` or `guid` is required: the file's parameter to load")),
            };
            if of.is_some() && of != def.of {
                return Err(bad(c, format!("`of` conflicts with the shared definition of `{}`", def.name)));
            }
            let (kind, of) = (def.kind, def.of);
            let f = s.model.objects.get(&to).ok_or_else(|| bad(c, format!("there's no object `{to}`")))?;
            let said = format!("shared parameter `{}` ({} in {})", def.name, def.guid, path.display());
            if let Some(q) = f.parameters.iter().find(|q| q.name == def.name || q.shared == Some(def.guid)) {
                return Err(bad(
                    c,
                    match q.shared {
                        Some(g) if g == def.guid => format!("object `{to}` has {said} already, as `{}`", q.name),
                        _ => format!("object `{to}` has a parameter `{}` already; {said} can't be added beside it", q.name),
                    },
                ));
            }
            // What the project holds already: one GUID is one name and one kind, one name one GUID.
            for (n, other) in s.model.objects.iter() {
                for q in other.parameters.iter() {
                    let Some(g) = q.shared else { continue };
                    if g == def.guid && q.name != def.name {
                        return Err(bad(
                            c,
                            format!("{said}: object `{n}` shares {g} as `{}`; one GUID is one name across the project", q.name),
                        ));
                    }
                    if g == def.guid && (q.kind != kind || q.of != of) {
                        return Err(bad(
                            c,
                            format!(
                                "{said} is {}: object `{n}` shares {g} as {}; one GUID is one kind across the project",
                                kind.said(),
                                q.kind.said()
                            ),
                        ));
                    }
                    if g != def.guid && q.name == def.name {
                        return Err(bad(
                            c,
                            format!("{said}: object `{n}` shares `{}` as {g}; one name is one GUID across the project", q.name),
                        ));
                    }
                }
            }
            let mut parameter = json!({"name": def.name, "kind": kind, "shared": def.guid, "instance": instance});
            if let Some(g) = under {
                parameter["group"] = json!(g);
            }
            if let Some(o) = of {
                parameter["of"] = json!(o);
            }
            let (name, guid) = (def.name.clone(), def.guid);
            let r = edit_definition(s, &json!({"name": to, "parameter": parameter}))?;
            Ok(json!({"object": to, "parameter": name, "guid": guid, "kind": kind, "instance": instance, "warnings": r["warnings"]}))
        }
        "export" => {
            let named = selected_object(c, &s.model, p)?;
            let shared: Vec<(String, crate::object::Parameter)> = match &named {
                Some(n) => {
                    let f = s.model.objects.get(n).ok_or_else(|| bad(c, format!("there's no object `{n}`")))?;
                    f.parameters.iter().filter(|q| q.shared.is_some()).map(|q| (n.clone(), q.clone())).collect()
                }
                None => s
                    .model
                    .objects
                    .iter()
                    .flat_map(|(n, f)| f.parameters.iter().filter(|q| q.shared.is_some()).map(move |q| (n.clone(), q.clone())))
                    .collect(),
            };
            if shared.is_empty() {
                let whose = named.as_ref().map_or("the project's objects have".to_string(), |n| format!("object `{n}` has"));
                return Err(bad(c, format!("{whose} no shared parameters to export")));
            }
            let group = string(c, p, "group")?.unwrap_or_else(|| named.clone().unwrap_or_else(|| "Exported Parameters".into()));
            let mut file = if path.exists() { read(&path)? } else { SharedFile::default() };
            let (mut added, mut kept) = (Vec::new(), Vec::new());
            let mut group_id = file.group(&group).map(|g| g.id);
            for (fam, q) in &shared {
                let Some(g) = q.shared else { continue };
                if added.contains(&q.name) {
                    continue;
                }
                if let Some(d) = file.parameters.iter().find(|d| d.guid == g) {
                    let same = d.name == q.name && d.kind == q.kind && d.of == q.of;
                    if !same {
                        return Err(bad(
                            c,
                            format!(
                                "the file holds {g} as `{}` ({}), which object `{fam}` holds as `{}` ({}): one GUID is one name and one kind",
                                d.name,
                                d.kind.said(),
                                q.name,
                                q.kind.said()
                            ),
                        ));
                    }
                    kept.push(q.name.clone());
                    continue;
                }
                if let Some(d) = file.parameters.iter().find(|d| d.name == q.name) {
                    return Err(bad(
                        c,
                        format!("the file holds `{}` as {}, which object `{fam}` shares as {g}: one name is one GUID", d.name, d.guid),
                    ));
                }
                let id = match group_id {
                    Some(id) => id,
                    None => {
                        let id = file.add_group(&group).map_err(|e| bad(c, e))?;
                        group_id = Some(id);
                        id
                    }
                };
                file.add(Definition {
                    guid: g,
                    name: q.name.clone(),
                    kind: q.kind,
                    of: q.of,
                    group: id,
                    visible: true,
                    description: String::new(),
                    modifiable: true,
                })
                .map_err(|e| bad(c, format!("object `{fam}`: {e}")))?;
                added.push(q.name.clone());
            }
            kept.sort();
            kept.dedup();
            if !added.is_empty() || !path.exists() {
                file.write(&path).map_err(|e| bad(c, e))?;
            }
            Ok(json!({"path": path, "group": group, "added": added, "kept": kept}))
        }
        other => Err(bad(c, format!("`action` is list, create, add_group, add, load or export, not `{other}`"))),
    }
}

pub(super) fn favorite(s: &mut Session, p: &Value) -> R {
    let c = "favorite";
    let action = string(c, p, "action")?.unwrap_or_else(|| "list".into());
    let kind = string(c, p, "kind")?.unwrap_or_else(|| "material".into());
    if kind == "title_block" {
        return Err(bad(c, "a title block is an object. Use `kind` object"));
    }
    if !matches!(kind.as_str(), "material" | "object") {
        return Err(bad(c, format!("choose material or object for `kind`, received `{kind}`")));
    }
    let path = match string(c, p, "path")? {
        Some(path) => PathBuf::from(path),
        None => favorites::default_path().ok_or_else(|| bad(c, "there's no folder to keep favorites in here: give `path`"))?,
    };
    let mut kept = Favorites::read(&path).map_err(|e| bad(c, e))?;
    let clean = |n: String| Some(n.trim().to_string()).filter(|n| !n.is_empty());
    let name = string(c, p, "name")?.and_then(clean);
    let rename = string(c, p, "as")?.and_then(clean);
    let need = || name.clone().ok_or_else(|| bad(c, format!("`name` is required: the {kind}'s")));
    match action.as_str() {
        "list" => {
            let materials: Vec<Value> = kept
                .materials
                .iter()
                .map(|(n, e)| json!({"name": n, "color": e.material.color, "texture": e.material.texture.as_ref().map(|t| t.kind.name())}))
                .collect();
            let objects: Vec<Value> = kept
                .objects
                .iter()
                .map(|(n, e)| json!({"name": n, "category": e.object.category, "variants": e.object.types.keys().collect::<Vec<_>>()}))
                .collect();
            Ok(json!({"path": path, "materials": materials, "objects":objects}))
        }
        "save" => {
            let name = need()?;
            let kept_as = rename.unwrap_or_else(|| name.clone());
            match kind.as_str() {
                "material" => {
                    let entry = MaterialEntry::of(&s.model, &name).ok_or_else(|| bad(c, format!("the library has no `{name}`")))?;
                    kept.materials.insert(kept_as.clone(), entry);
                }
                _ => {
                    let entry = ObjectEntry::of(&s.model, &name).ok_or_else(|| bad(c, format!("the project has no object `{name}`")))?;
                    kept.objects.insert(kept_as.clone(), entry);
                }
            }
            kept.check().and_then(|()| kept.write(&path)).map_err(|e| bad(c, e))?;
            Ok(json!({"saved": kept_as, "kind": kind, "path": path}))
        }
        "delete" => {
            let name = need()?;
            let gone = match kind.as_str() {
                "material" => kept.materials.remove(&name).is_some(),
                _ => kept.objects.remove(&name).is_some(),
            };
            if !gone {
                return Err(bad(c, format!("there's no favorite {} `{name}`", kind.replace('_', " "))));
            }
            kept.write(&path).map_err(|e| bad(c, e))?;
            Ok(json!({"deleted": name, "kind": kind}))
        }
        "load" => {
            let name = need()?;
            let as_name = rename.unwrap_or_else(|| name.clone());
            let replace = flag(c, p, "replace")?;
            let m = s.model_mut();
            if kind == "material" {
                let entry = kept.materials.get(&name).ok_or_else(|| bad(c, format!("there's no favorite material `{name}`")))?;
                if m.materials.contains_key(&as_name) && !replace {
                    return Err(bad(c, format!("the library has `{as_name}` already: load it `as` another name, or `replace` it")));
                }
                entry.bring_into(m, &as_name).map_err(|e| bad(c, e))?;
                prune_images(m);
            } else {
                let entry = kept.objects.get(&name).ok_or_else(|| bad(c, format!("there's no favorite object `{name}`")))?;
                if m.objects.contains_key(&as_name) && !replace {
                    return Err(bad(c, format!("the project has object `{as_name}` already: load it `as` another name, or `replace` it")));
                }
                // The materials it's made of that the project hasn't come with it; the project's own of the same name stay.
                for (n, material) in &entry.materials {
                    if !m.materials.contains_key(n) {
                        material.bring_into(m, n).map_err(|e| bad(c, e))?;
                    }
                }
                m.objects.insert(as_name.clone(), entry.object.clone());
                m.adopt_materials();
            }
            Ok(json!({"loaded": as_name, "kind": kind}))
        }
        other => Err(bad(c, format!("`action` is list, save, load or delete, not `{other}`"))),
    }
}

pub(super) fn object_index(m: &Model) -> Value {
    let all: Map<String, Value> = m
        .objects
        .iter()
        .map(|(n, f)| {
            let parameters: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
            (
                n.clone(),
                json!({
                    "id": f.library_id, "category": f.category, "variants": f.types.keys().collect::<Vec<_>>(), "inputs": parameters,
                    "connectors": f.connectors.iter().map(|c| {
                        let mut o = json!({"kind": c.kind});
                        if let Some(x) = c.system { o["system"] = json!(x); }
                        if let Some(x) = c.domain { o["domain"] = json!(x); }
                        if !c.name.is_empty() { o["name"] = json!(c.name); }
                        o
                    }).collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    Value::Object(all)
}
