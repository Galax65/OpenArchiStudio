//! Technical standards, building codes and their checks.

use super::*;

/// Why a built-in standard refuses a change, and what the person can do instead.
pub(super) fn standard_lock(m: &Model, what: &str) -> String {
    let std = m.standard();
    format!(
        "the project follows the built-in standard `{}`: its {what} are read-only. Make your own copy: `custom_standard {{name: \"{} — office\", like: \"{}\", from_project: true, set: true}}`",
        std.short_name(),
        std.short_name(),
        std.code()
    )
}

/// Why a built-in standard refuses a change to the annotation types it owns.
pub(super) fn standard_types_lock(m: &Model) -> String {
    format!(
        "the built-in standard `{}` is read-only: it owns its level heads, spot elevations, section and elevation types and text \
         types; change them in your own copy of the standard",
        m.standard().short_name()
    )
}

/// A type of the project's that would be replaced by one of `definition`'s of the same name, if any: only the kinds the
/// command writes (`annotation` for every type, `dimension` for the adopted level/spot/section/elevation types).
pub(super) fn standard_conflicts(
    m: &Model,
    definition: &crate::standards::StandardDefinition,
    annotation: bool,
    dimension: bool,
) -> Option<String> {
    let levels = annotation || dimension;
    let text = annotation;
    if !levels && !text {
        return None;
    }
    if let Some(name) = definition.level_heads.keys().find(|n| m.level_types.get(*n).is_some_and(|t| *t != definition.level_heads[*n])) {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.spot_elevations.keys().find(|n| m.spot_elevation_types.get(*n).is_some_and(|t| *t != definition.spot_elevations[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.section_types.keys().find(|n| m.section_types.get(*n).is_some_and(|t| *t != definition.section_types[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) =
        definition.elevation_types.keys().find(|n| m.elevation_types.get(*n).is_some_and(|t| *t != definition.elevation_types[*n]))
    {
        return Some(name.clone());
    }
    if let Some(name) = definition.text_types.keys().find(|n| m.text_types.get(*n).is_some_and(|t| *t != definition.text_types[*n])) {
        return Some(name.clone());
    }
    None
}

/// Why adopting the standard's annotation types refuses a change to a type.
pub(super) fn adopted_type_lock(m: &Model, what: &str, wanted: &str) -> String {
    format!(
        "the project adopts the {what} of the technical standard `{}` (`{wanted}`): a {what} can't be changed while Adopt Dimensions & \
         Annotations is on. Change the standard (`custom_standard` for one of the project's), or turn it off: \
         `standard {{\"adopt_dimension_types\": false}}`",
        m.standard().short_name()
    )
}

pub(super) fn standard(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardRef, TechnicalStandard};
    let c = "standard";
    only(
        c,
        p,
        &[
            "set",
            "adapt_all",
            "adapt_line_weights",
            "adapt_object_styles",
            "adapt_units",
            "adapt_annotation_types",
            "adopt_dimension_types",
            "overwrite",
        ],
    )?;
    if let Some(name) = string(c, p, "set")? {
        let reference = match TechnicalStandard::from_code(&name) {
            Some(std) => StandardRef::Builtin(std),
            None if s.model.standards.contains_key(&name) => StandardRef::Custom(name.clone()),
            None => {
                return Err(bad(
                    c,
                    format!("`set` is nbr, iso, ansi, eu, jis, ua or the name of a standard of the project's, not `{name}`"),
                ));
            }
        };
        let definition = match &reference {
            StandardRef::Builtin(std) => std.definition().clone(),
            StandardRef::Custom(name) => match s.model.standards.get(name) {
                Some(definition) => definition.clone(),
                None => return Err(bad(c, format!("there's no technical standard `{name}` of the project's"))),
            },
        };
        let flag = |key: &str, default: bool| -> Result<bool, String> {
            match p.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(Value::Bool(b)) => Ok(*b),
                Some(v) => Err(bad(c, format!("`{key}` is true or false, not {v}"))),
            }
        };
        let adapt_all = flag("adapt_all", true)?;
        let (lw, os, un) =
            (flag("adapt_line_weights", adapt_all)?, flag("adapt_object_styles", adapt_all)?, flag("adapt_units", adapt_all)?);
        let annotation = flag("adapt_annotation_types", adapt_all)?;
        // Adopting the standard's dimension type is a project setting that outlives the command; it keeps its state unless
        // the command says otherwise, so an older `standard {set}` still changes no dimension.
        let dimensions = flag("adopt_dimension_types", s.model.adopt_dimension_types)?;
        // A type of the project's with the same name is never silently written over: the person changes or renames it first,
        // or says `overwrite: true`.
        // Only a built-in standard's own types are protected: a project's own standard is the project's to re-apply.
        if matches!(reference, StandardRef::Builtin(_))
            && !flag("overwrite", false)?
            && let Some(conflict) = standard_conflicts(&s.model, &definition, annotation, dimensions)
        {
            return Err(bad(
                c,
                format!(
                    "the project already has a type `{conflict}` that differs from the standard's; rename it or change it first, \
                     then apply the standard (or give `overwrite: true`)"
                ),
            ));
        }
        s.model_mut().apply_standard(reference, lw, os, un, annotation, dimensions);
    }
    let m = &s.model;
    let definition = m.standard_definition();
    let differs = m.standard_differs();
    let custom = matches!(m.standard, Some(StandardRef::Custom(_)));
    Ok(json!({
        "standard": m.standard_code().unwrap_or("iso"),
        "name": definition.name,
        "custom": custom,
        "based_on": serde_json::to_value(&definition.base).ok().unwrap_or(Value::Null),
        "locked": m.standard_locked(),
        "adopt_dimension_types": m.adopt_dimension_types,
        "dimension_type": definition.standard_dimension().0,
        "level_type": definition.adopted_level_head().map(|(name, _)| name.clone()),
        "spot_type": definition.adopted_spot_elevation().map(|(name, _)| name.clone()),
        "section_type": definition.adopted_section_type().map(|(name, _)| name.clone()),
        "elevation_type": definition.adopted_elevation_type().map(|(name, _)| name.clone()),
        "text_type": definition.adopted_text_type().map(|(name, _)| name.clone()),
        "objects": definition.annotation_objects.keys().cloned().collect::<Vec<_>>(),
        "title_block": definition.adopted_title_block().map(|(name, block)| json!({
            "name": name, "width": block.width, "height": block.height
        })),
        "owned": {
            "level": definition.level_heads.keys().cloned().collect::<Vec<_>>(),
            "spot": definition.spot_elevations.keys().cloned().collect::<Vec<_>>(),
            "section": definition.section_types.keys().cloned().collect::<Vec<_>>(),
            "elevation": definition.elevation_types.keys().cloned().collect::<Vec<_>>(),
            "text": definition.text_types.keys().cloned().collect::<Vec<_>>(),
        },
        "differs": {
            "line_weights": differs.line_weights,
            "object_styles": differs.object_styles,
            "annotation_types": differs.annotation_types,
            "section_types": differs.section_types,
            "elevation_types": differs.elevation_types,
            "text_types": differs.text_types,
            "annotation_objects": differs.annotation_objects,
        },
        "short_name": m.standard().short_name(),
        "region": definition.region,
        "governing_body": definition.governing_body,
        "description": definition.description,
        "references": definition.references,
        "projection": definition.projection.name(),
        "default_units": definition.default_units.name(),
        "default_sheet_size": m.standard().default_sheet_size(),
        "all": TechnicalStandard::ALL.iter().map(|s| json!({
            "code": s.code(),
            "name": s.name(),
            "short_name": s.short_name(),
            "region": s.region(),
            "description": s.description(),
            "references": s.reference_standards(),
            "custom": false,
        })).chain(m.standards.iter().map(|(name, d)| json!({
            "code": name,
            "name": d.name,
            "short_name": d.name,
            "region": d.region,
            "description": d.description,
            "references": d.references,
            "custom": true,
            "based_on": serde_json::to_value(&d.base).ok().unwrap_or(Value::Null),
        }))).collect::<Vec<_>>()
    }))
}

pub(super) fn custom_standard(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardBase, StandardRef, TechnicalStandard};
    let c = "custom_standard";
    let fields = [
        "base",
        "region",
        "governing_body",
        "references",
        "description",
        "projection",
        "default_units",
        "sheets",
        "line_weights",
        "object_styles",
        "dimension_style",
        "dimension_type_name",
        "dimension_type",
        "level_type_name",
        "spot_type_name",
        "level_heads",
        "spot_elevations",
        "section_types",
        "elevation_types",
        "section_type_name",
        "elevation_type_name",
        "text_types",
        "text_type_name",
        "annotation_objects",
        "title_block_name",
        "title_block",
    ];
    let control = ["name", "like", "from_project", "set", "rename", "delete"];
    only(c, p, &[&control[..], &fields[..]].concat())?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        return Ok(json!({
            "standards": m.standards.iter().map(|(name, d)| json!({
                "name": name,
                "base": serde_json::to_value(&d.base).ok().unwrap_or(Value::Null),
                "region": d.region,
                "description": d.description,
                "custom": true,
            })).collect::<Vec<_>>(),
            "builtins": TechnicalStandard::ALL.iter().map(|std| json!({
                "code": std.code(),
                "name": std.name(),
                "custom": false,
            })).collect::<Vec<_>>(),
            "active": m.standard_code(),
        }));
    };
    let delete = flag(c, p, "delete")?;
    let set = flag(c, p, "set")?;
    let from_project = flag(c, p, "from_project")?;
    let rename = name_param(c, p, "rename")?;
    let like = name_param(c, p, "like")?;
    let m = s.model_mut();
    if delete {
        if matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name) {
            return Err(bad(c, format!("`{name}` is the project's standard; follow another before deleting it")));
        }
        if let Some((used, _)) = m.standards.iter().find(|(_, d)| d.base.as_ref().and_then(|b| b.custom.as_deref()) == Some(name.as_str()))
        {
            return Err(bad(c, format!("`{name}` is the standard `{used}` is based on; delete or base it another way first")));
        }
        if m.standards.remove(&name).is_none() {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        }
        return Ok(json!({"deleted": name}));
    }
    if let Some(to) = rename {
        if to == name {
            return Ok(json!({"name": name}));
        }
        if TechnicalStandard::from_code(&to).is_some() {
            return Err(bad(c, format!("`{to}` is a code or name of a built-in standard; name it another way")));
        }
        if m.standards.contains_key(&to) {
            return Err(bad(c, format!("there's already a technical standard `{to}` in the project")));
        }
        let Some(mut definition) = m.standards.remove(&name) else {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        };
        let before = definition.clone();
        definition.name = to.clone();
        definition.name_owned_types(&to);
        m.standards.insert(to.clone(), definition.clone());
        // Every type and object the standard owns moves with it, in the project and in everything that names one.
        let moved = |old: Option<&String>, new: Option<&String>| old.cloned().zip(new.cloned()).filter(|(o, n)| o != n);
        if let Some((old, new)) = moved(before.level_type_name.as_ref(), definition.level_type_name.as_ref()) {
            if let Some(value) = m.level_types.remove(&old) {
                m.level_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::LevelType, &old, &new);
        }
        if let Some((old, new)) = moved(before.spot_type_name.as_ref(), definition.spot_type_name.as_ref()) {
            if let Some(value) = m.spot_elevation_types.remove(&old) {
                m.spot_elevation_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::SpotElevationType, &old, &new);
        }
        if let Some((old, new)) = moved(before.section_type_name.as_ref(), definition.section_type_name.as_ref()) {
            if let Some(value) = m.section_types.remove(&old) {
                m.section_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::SectionType, &old, &new);
        }
        if let Some((old, new)) = moved(before.elevation_type_name.as_ref(), definition.elevation_type_name.as_ref()) {
            if let Some(value) = m.elevation_types.remove(&old) {
                m.elevation_types.insert(new.clone(), value);
            }
            rename_entry(m, &LibKind::ElevationType, &old, &new);
        }
        for (size, old) in before.text_types.iter().map(|(n, t)| (t.size, n.clone())) {
            let new = format!("{to} – Text {size:.1}");
            if old != new {
                if let Some(value) = m.text_types.remove(&old) {
                    m.text_types.insert(new.clone(), value);
                }
                rename_entry(m, &LibKind::TextType, &old, &new);
            }
        }
        for old in before.annotation_objects.keys() {
            let suffix = old.split_once(" – ").map_or(old.as_str(), |(_, suffix)| suffix);
            let new = format!("{to} – {suffix}");
            if old != &new {
                if let Some(value) = m.objects.remove(old) {
                    m.objects.insert(new.clone(), value);
                }
                rename_entry(m, &LibKind::Object, old, &new);
            }
        }
        rename_entry(m, &LibKind::Standard, &name, &to);
        return Ok(json!({"name": to, "standard": definition, "renamed": name}));
    }
    let creating = !m.standards.contains_key(&name);
    if !creating && p.as_object().is_some_and(|o| o.keys().all(|k| k == "name")) {
        let m = &*s.model;
        let definition = m.standards.get(&name);
        return Ok(json!({
            "name": name,
            "standard": definition,
            "active": matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name),
            "locked": m.standard_locked(),
            "created": false,
        }));
    }
    if creating {
        if TechnicalStandard::from_code(&name).is_some() {
            return Err(bad(c, format!("`{name}` is a code or name of a built-in standard; name it another way")));
        }
        if m.standards.len() >= crate::standards::MAX_STANDARDS {
            return Err(bad(
                c,
                format!("the project has {} technical standards; it holds up to {}", m.standards.len(), crate::standards::MAX_STANDARDS),
            ));
        }
    } else if like.is_some() {
        return Err(bad(c, format!("`{name}` is a standard already; change its fields, not the one it starts from")));
    }
    let mut definition = if creating {
        let (definition, base) = match like.as_deref() {
            Some(like) => match TechnicalStandard::from_code(like) {
                Some(std) => (std.definition().clone(), Some(StandardBase { builtin: Some(std), custom: None })),
                None => match m.standards.get(like) {
                    Some(d) => (d.clone(), Some(StandardBase { builtin: d.base_builtin(), custom: Some(like.to_string()) })),
                    None => {
                        return Err(bad(c, format!("there's no built-in technical standard or one of the project's called `{like}`")));
                    }
                },
            },
            None if from_project => {
                let base = match &m.standard {
                    Some(StandardRef::Custom(active)) => {
                        Some(StandardBase { builtin: m.standard_definition().base_builtin(), custom: Some(active.clone()) })
                    }
                    Some(StandardRef::Builtin(std)) => Some(StandardBase { builtin: Some(*std), custom: None }),
                    None => None,
                };
                (m.standard_definition().into_owned(), base)
            }
            None => (TechnicalStandard::Iso.definition().clone(), None),
        };
        let mut definition = definition;
        definition.name = name.clone();
        definition.base = base;
        if from_project {
            definition.line_weights = m.line_weights().into_owned();
            // The categories the standard owns take the project's effective pens, the ones it starts with too, so editing any
            // of them is kept by the copy.
            let mut styles = definition.object_styles.clone();
            for category in styles.keys().cloned().collect::<Vec<_>>() {
                styles.insert(category.clone(), m.object_style(&category));
            }
            for category in m.object_styles.keys() {
                styles.insert(category.clone(), m.object_style(category));
            }
            definition.object_styles = styles;
            // A standard owns one level head, one spot elevation, one section, one elevation and one text type: the ones
            // the project reads now.
            let level = m
                .adopt_dimension_types
                .then(|| m.adopted_level_type_name())
                .flatten()
                .or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned());
            definition.level_heads = level.and_then(|name| m.level_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let spot = m
                .adopt_dimension_types
                .then(|| m.adopted_spot_type_name())
                .flatten()
                .or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned());
            definition.spot_elevations =
                spot.and_then(|name| m.spot_elevation_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let section = m
                .adopt_dimension_types
                .then(|| m.adopted_section_type_name())
                .flatten()
                .or_else(|| crate::headings::default_section_type(&m.section_types).cloned());
            definition.section_types =
                section.and_then(|name| m.section_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let elevation = m
                .adopt_dimension_types
                .then(|| m.adopted_elevation_type_name())
                .flatten()
                .or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned());
            definition.elevation_types =
                elevation.and_then(|name| m.elevation_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            let text = m.adopted_text_type_name().or_else(|| crate::text::default_types().keys().next().cloned());
            definition.text_types = text.and_then(|name| m.text_types.get(&name).cloned().map(|t| (name, t))).into_iter().collect();
            // The annotation objects those types draw with are the copy's too.
            let mut headings: Vec<&crate::headings::Heading> = Vec::new();
            if let Some((_, t)) = definition.adopted_level_head() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_spot_elevation() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_section_type() {
                headings.push(&t.heading);
            }
            if let Some((_, t)) = definition.adopted_elevation_type() {
                headings.push(&t.heading);
            }
            let objects: Vec<String> = headings.iter().filter_map(|h| h.object.as_ref().map(|f| f.name.clone())).collect();
            definition.annotation_objects.clear();
            for object in objects {
                if let Some(owned) = m.objects.get(&object) {
                    definition.annotation_objects.insert(object, owned.clone());
                }
            }
        }
        // Each preset owns types of its own, named after it, as its dimension type is: a copy never writes over another
        // standard's level head, spot elevation, section, elevation, text type or object.
        definition.name_owned_types(&name);
        // One of each belongs to the standard; other types of the project stay the project's.
        if let Some((name, t)) = definition.adopted_level_head().map(|(name, t)| (name.clone(), t.clone())) {
            definition.level_heads = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_spot_elevation().map(|(name, t)| (name.clone(), t.clone())) {
            definition.spot_elevations = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_section_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.section_types = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_elevation_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.elevation_types = BTreeMap::from([(name, t)]);
        }
        if let Some((name, t)) = definition.adopted_text_type().map(|(name, t)| (name.clone(), t.clone())) {
            definition.text_types = BTreeMap::from([(name, t)]);
        }
        definition
    } else {
        let Some(definition) = m.standards.get(&name).cloned() else {
            return Err(bad(c, format!("there's no technical standard `{name}` of the project's")));
        };
        if from_project {
            return Err(bad(c, format!("`{name}` is a standard already; `from_project` starts a new one from the project")));
        }
        definition
    };
    let mut value = serde_json::to_value(&definition).map_err(|e| bad(c, e.to_string()))?;
    if let Some(o) = value.as_object_mut() {
        for (key, given) in p.as_object().into_iter().flatten() {
            if !control.contains(&key.as_str()) {
                o.insert(key.clone(), given.clone());
            }
        }
    }
    definition = serde_json::from_value(value).map_err(|e| bad(c, format!("its fields are those of a technical standard: {e}")))?;
    definition.name = name.clone();
    definition.check().map_err(|e| bad(c, e))?;
    m.standards.insert(name.clone(), definition.clone());
    let active = matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name);
    let edits = p.as_object().is_some_and(|o| o.keys().any(|k| !control.contains(&k.as_str())));
    if set || (active && edits) {
        // A copy made from the project keeps the project's units: Duplicate changes no drawing.
        let adapt_units = set && !from_project;
        // Adopting dimension types is a project setting: editing a standard keeps it as it is.
        let adopt = m.adopt_dimension_types;
        m.apply_standard(StandardRef::Custom(name.clone()), true, true, adapt_units, true, adopt);
    }
    let m = &*s.model;
    Ok(json!({
        "name": name,
        "standard": definition,
        "active": matches!(&m.standard, Some(StandardRef::Custom(active)) if active == &name),
        "locked": m.standard_locked(),
        "created": creating,
    }))
}

/// A standard as a `.oasstd` file holds it.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StandardFile {
    pub(super) format: String,
    pub(super) version: u32,
    pub(super) standard: crate::standards::StandardDefinition,
}

/// The most a `.oasstd` holds; a standard is bounded far below it.
pub(super) const MAX_STANDARD_FILE: usize = 4 << 20;

pub(super) fn custom_standard_export(s: &mut Session, p: &Value) -> R {
    let c = "custom_standard_export";
    only(c, p, &["name", "path"])?;
    let name = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name`, a standard of the project's, is required"))?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .oasstd file to write, is required"))?;
    let definition =
        s.model.standards.get(&name).cloned().ok_or_else(|| bad(c, format!("there's no technical standard `{name}` of the project's")))?;
    let file = StandardFile { format: "openarchistudio-standard".into(), version: 1, standard: definition };
    let text = serde_json::to_string_pretty(&file).map_err(|e| bad(c, e.to_string()))?;
    let path = crate::files::named(PathBuf::from(path), &[crate::files::STANDARD]);
    std::fs::write(&path, text).map_err(|e| bad(c, format!("writing {}: {e}", path.display())))?;
    Ok(json!({"name": name, "path": path.to_string_lossy()}))
}

pub(super) fn custom_standard_import(s: &mut Session, p: &Value) -> R {
    use crate::standards::{StandardRef, TechnicalStandard};
    let c = "custom_standard_import";
    only(c, p, &["path", "name", "set", "replace"])?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, a .oasstd file, is required"))?;
    crate::files::require_extension(Path::new(&path), crate::files::STANDARD).map_err(|e| bad(c, e))?;
    let text = std::fs::read_to_string(&path).map_err(|e| bad(c, format!("reading {path}: {e}")))?;
    if text.len() > MAX_STANDARD_FILE {
        return Err(bad(c, format!("{path} is larger than a standard's file holds, {MAX_STANDARD_FILE} bytes")));
    }
    let file: StandardFile = serde_json::from_str(&text).map_err(|e| bad(c, format!("{path} isn't a .oasstd file: {e}")))?;
    if file.format != "openarchistudio-standard" || file.version != 1 {
        return Err(bad(c, format!("{path}: unsupported standard format {} version {}", file.format, file.version)));
    }
    let mut definition = file.standard;
    let name = name_param(c, p, "name")?.unwrap_or_else(|| definition.name.clone());
    if TechnicalStandard::from_code(&name).is_some() {
        return Err(bad(c, format!("`{name}` is a code or name of a built-in standard; name it another way")));
    }
    let replace = flag(c, p, "replace")?;
    let set = flag(c, p, "set")?;
    let m = s.model_mut();
    let existing = m.standards.contains_key(&name);
    if existing && !replace {
        return Err(bad(c, format!("there's already a technical standard `{name}`; give `name` or `replace: true`")));
    }
    if !existing && m.standards.len() >= crate::standards::MAX_STANDARDS {
        return Err(bad(
            c,
            format!("the project has {} technical standards; it holds up to {}", m.standards.len(), crate::standards::MAX_STANDARDS),
        ));
    }
    definition.name = name.clone();
    definition.check().map_err(|e| bad(c, e))?;
    m.standards.insert(name.clone(), definition);
    if set {
        let adopt = m.adopt_dimension_types;
        m.apply_standard(StandardRef::Custom(name.clone()), true, true, false, true, adopt);
    }
    let m = &*s.model;
    Ok(json!({"name": name, "imported": !existing, "replaced": existing, "set": m.standard_code() == Some(name.as_str())}))
}

pub(super) fn building_code(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code(s, p)
}

pub(super) fn building_code_export(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code_export(s, p)
}

pub(super) fn building_code_import(s: &mut Session, p: &Value) -> R {
    crate::codes::command::building_code_import(s, p)
}

pub(super) fn code_rules(s: &mut Session, p: &Value) -> R {
    crate::codes::command::code_rules(s, p)
}

pub(super) fn site_climate(s: &mut Session, p: &Value) -> R {
    crate::codes::command::site_climate(s, p)
}

pub(super) fn code_check(s: &mut Session, p: &Value) -> R {
    crate::codes::command::code_check(s, p)
}
