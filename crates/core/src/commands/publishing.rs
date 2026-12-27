//! Print sets and publishing sets.

use super::*;

pub(super) fn print_set(s: &mut Session, p: &Value) -> R {
    let c = "print_set";
    only(c, p, &["name", "views", "add", "remove", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let sets: Vec<Value> = m
            .print_sets
            .iter()
            .map(|(name, set)| {
                let views: Vec<Value> = set
                    .views
                    .iter()
                    .filter_map(|g| {
                        let id = m.elements.id(*g)?;
                        let kind = crate::export::kind_of(m, Some(id))?;
                        Some(json!({"id": id, "title": crate::export::title(m, Some(id), kind)}))
                    })
                    .collect();
                json!({"name": name, "id": m.library.id(&LibKind::PrintSet, name), "views": views})
            })
            .collect();
        return Ok(json!({"print_sets": sets}));
    };
    // A list of views, each a printable element, as GUIDs.
    let list = |m: &Model, key: &str| -> Result<Option<Vec<Guid>>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(v @ Value::Object(_)) => {
                only(c, v, &["publisher", "branch"])?;
                let name = name_param(c, v, "publisher")?.ok_or_else(|| bad(c, "expected a publisher name"))?;
                let tree = m
                    .publish_sets
                    .get(&name)
                    .and_then(|set| set.selection.as_ref())
                    .ok_or_else(|| bad(c, format!("no source selection for publisher `{name}`")))?;
                let branch = string(c, v, "branch")?
                    .map(|s| Guid::parse(&s).ok_or_else(|| bad(c, "expected a publisher branch GUID")))
                    .transpose()?;
                tree.views(m, branch).map(Some).map_err(|why| bad(c, why))
            }
            Some(Value::Array(a)) if a.len() <= crate::printset::MAX_VIEWS => a
                .iter()
                .map(|v| {
                    let id = export_source(c, m, v)?.ok_or_else(|| bad(c, "the whole project isn't a view a print set can hold"))?;
                    let g = m.elements.guid(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
                    if !crate::printset::printable(m, g) {
                        return Err(bad(c, format!("element {id} isn't a view, a sheet or a schedule a print set can hold")));
                    }
                    Ok(g)
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(v) => Err(bad(c, format!("`{key}` must be a list of up to {} view ids, got {v}", crate::printset::MAX_VIEWS))),
            None => Ok(None),
        }
    };
    let views = list(&s.model, "views")?;
    let add = list(&s.model, "add")?;
    let remove = list(&s.model, "remove")?;
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.print_sets.remove(&name).is_none() {
            return Err(bad(c, format!("there's no print set `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let was = m.print_sets.get(&name).cloned();
    let mut set = match (views, was) {
        (Some(views), _) => crate::printset::PrintSet { views },
        (None, Some(was)) => was,
        (None, None) => return Err(bad(c, format!("there's no print set `{name}`; a new one needs `views`"))),
    };
    for g in add.unwrap_or_default() {
        if !set.views.contains(&g) {
            set.views.push(g);
        }
    }
    if let Some(remove) = remove {
        set.views.retain(|g| !remove.contains(g));
    }
    let mut seen = BTreeSet::new();
    set.views.retain(|g| seen.insert(*g));
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.print_sets.contains_key(&to) {
                return Err(bad(c, format!("there's already a print set `{to}`")));
            }
            m.print_sets.remove(&name);
            rename_entry(m, &LibKind::PrintSet, &name, &to);
            to
        }
        _ => name,
    };
    set.check(&name).map_err(|e| bad(c, e))?;
    if !m.print_sets.contains_key(&name) && m.print_sets.len() >= crate::printset::MAX_SETS {
        return Err(bad(c, format!("the project holds up to {} print sets", crate::printset::MAX_SETS)));
    }
    let count = set.views.len();
    m.print_sets.insert(name.clone(), set);
    Ok(json!({"name": name, "views": count}))
}

pub(super) fn publish_set(s: &mut Session, p: &Value) -> R {
    let c = "publish_set";
    only(c, p, &["name", "folder", "folders", "overwrite", "rename", "duplicate", "delete", "timings", "selection"])?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let sets: Vec<Value> = m
            .publish_sets
            .iter()
            .map(|(name, set)| {
                json!({"name": name, "id": m.library.id(&LibKind::PublishSet, name), "folder": set.folder, "overwrite": set.overwrite,
                    "folders": set.folders, "selection": set.selection})
            })
            .collect();
        return Ok(json!({"publish_sets": sets}));
    };
    // The folders given: each print set one the project has, each format one this exports to, by its id.
    let folders = match p.get("folders") {
        v if absent(v) => None,
        Some(v) => {
            let mut folders: Vec<crate::publish::Folder> =
                serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`folders` is a list of {{name, entries}}: {e}")))?;
            for e in folders.iter_mut().flat_map(|f| &mut f.entries) {
                e.print_set = e.print_set.trim().to_string();
                if !s.model.print_sets.contains_key(&e.print_set) {
                    return Err(bad(c, format!("there's no print set `{}`; `print_set` makes one", e.print_set)));
                }
                let format = s.exports.find(&e.format).map_err(|why| bad(c, why))?;
                if format.status() == crate::export::Status::Planned {
                    return Err(bad(c, format!("{} export isn't written yet", format.label())));
                }
                e.format = format.id().to_string();
            }
            Some(folders)
        }
        None => None,
    };
    let folder = string(c, p, "folder")?;
    let overwrite = if absent(p.get("overwrite")) { None } else { Some(flag(c, p, "overwrite")?) };
    let rename = name_param(c, p, "rename")?;
    let duplicate = name_param(c, p, "duplicate")?;
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.publish_sets.remove(&name).is_none() {
            return Err(bad(c, format!("there's no publishing set `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let room = |m: &Model| {
        if m.publish_sets.len() >= crate::publish::MAX_SETS {
            return Err(bad(c, format!("the project holds up to {} publishing sets", crate::publish::MAX_SETS)));
        }
        Ok(())
    };
    if let Some(to) = duplicate {
        let set = m.publish_sets.get(&name).cloned().ok_or_else(|| bad(c, format!("there's no publishing set `{name}`")))?;
        if m.publish_sets.contains_key(&to) {
            return Err(bad(c, format!("there's already a publishing set `{to}`")));
        }
        room(m)?;
        set.check(&to).map_err(|e| bad(c, e))?;
        let entries = set.len();
        m.publish_sets.insert(to.clone(), set);
        return Ok(json!({"name": to, "entries": entries}));
    }
    let mut set = match m.publish_sets.get(&name) {
        Some(was) => was.clone(),
        None => {
            room(m)?;
            crate::publish::PublishSet::default()
        }
    };
    if let Some(value) = p.get("selection") {
        set.selection = serde_json::from_value(value.clone()).map_err(|e| bad(c, format!("invalid publisher selection: {e}")))?;
    }
    if let Some(folders) = folders {
        set.folders = folders;
    }
    if let Some(folder) = folder {
        set.folder = folder.trim().to_string();
    }
    if let Some(overwrite) = overwrite {
        set.overwrite = overwrite;
    }
    if let Some(timings) = p.get("timings") {
        let timings: Vec<crate::publish::TimedEntry> =
            serde_json::from_value(timings.clone()).map_err(|e| bad(c, format!("`timings` is a list of completed exports: {e}")))?;
        set.record_times(&timings);
    }
    let name = match rename {
        Some(to) if to != name => {
            if m.publish_sets.contains_key(&to) {
                return Err(bad(c, format!("there's already a publishing set `{to}`")));
            }
            if m.publish_sets.remove(&name).is_none() {
                return Err(bad(c, format!("there's no publishing set `{name}` to rename")));
            }
            rename_entry(m, &LibKind::PublishSet, &name, &to);
            to
        }
        _ => name,
    };
    set.check(&name).map_err(|e| bad(c, e))?;
    let entries = set.len();
    m.publish_sets.insert(name.clone(), set);
    Ok(json!({"name": name, "entries": entries}))
}

pub(super) fn publish(s: &mut Session, p: &Value) -> R {
    let c = "publish";
    only(c, p, &["name", "folder"])?;
    let name = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: a publishing set (`publish_set` lists them)"))?;
    let set = s.model.publish_sets.get(&name).ok_or_else(|| bad(c, format!("there's no publishing set `{name}`")))?;
    let given = string(c, p, "folder")?.map(PathBuf::from);
    let root = set.root(s.path.as_deref(), given.as_deref()).map_err(|e| bad(c, e))?;
    let model = super::files::output_images(s, s.model.published_image_views(&name));
    let report = crate::publish::run(&model, &s.exports, &name, &root, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    if report.written.is_empty() {
        let why: Vec<String> = report.failed.iter().map(|f| format!("{}: {}", f.of, f.error)).collect();
        return Err(bad(c, format!("nothing was written; {}", why.join("; "))));
    }
    if s.read_only.is_none()
        && !report.published.is_empty()
        && let Some(set) = s.model_mut().publish_sets.get_mut(&name)
    {
        set.record_times(&report.published);
    }
    Ok(json!(report))
}
