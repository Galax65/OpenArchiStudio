//! Native project files and the extensions accepted for opening and linking older models.
use std::path::{Path, PathBuf};

/// A project's, which Save As offers first.
pub const PROJECT: &str = "arch";
/// A project's backup, the recovery copy autosave keeps.
pub const BACKUP: &str = "bimb";
pub const TEMPLATE: &str = "bimt";
pub const OBJECT: &str = "oas";
pub const PACKAGE: &str = "oaslib";
pub const LEGACY_OBJECT: &str = "bimf";
/// A project's assets taken out to share: materials, fill types and patterns, line patterns and styles, and pictures
/// (`bima.rs`).
pub const ASSETS: &str = "bima";
/// A technical standard of the project's, taken out to share or brought back (`standards.rs`).
pub const STANDARD: &str = "bimstd";

/// Older project files can be opened, but Save As always suggests the native extension.
pub const LEGACY: [&str; 3] = ["bimc", "bimcraft", "revcraft"];
/// An object before the short names.
pub const JSON_OBJECT: &str = "json";

/// Every extension a project is read under, the default first.
pub const PROJECTS: [&str; 6] = [PROJECT, TEMPLATE, BACKUP, LEGACY[0], LEGACY[1], LEGACY[2]];
/// Native models and IFC files offered by the project and link dialogs.
pub const MODELS: [&str; 7] = [PROJECT, TEMPLATE, BACKUP, LEGACY[0], LEGACY[1], LEGACY[2], "ifc"];
/// What Save As offers: a project or a template.
pub const SAVED: [&str; 2] = [PROJECT, TEMPLATE];
/// What an object dialog lists, the one Save Object writes first.
pub const OBJECT_SOURCES: [&str; 3] = [OBJECT, LEGACY_OBJECT, JSON_OBJECT];

pub fn is_object(path: &Path) -> bool {
    has(path, &[OBJECT])
}

pub fn object_source(name: &str, f: &crate::object::ObjectDefinition) -> Result<serde_json::Value, String> {
    let mut definition = serde_json::to_value(f).map_err(|e| e.to_string())?;
    definition["name"] = name.into();
    openarchistudio_oas::encode(definition)
}

/// The editor, migration commands and both desktops accept the same object data.
pub fn decode_object(path: &Path, data: serde_json::Value) -> Result<serde_json::Value, String> {
    if is_object(path) || data.get("oas").is_some() { openarchistudio_oas::decode(data) } else { Ok(data) }
}

fn has<S: AsRef<str>>(path: &Path, extensions: &[S]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x.as_ref())))
}

/// Whether `path` is named as a project of any of its names.
pub fn is_project(path: &Path) -> bool {
    has(path, &PROJECTS)
}

pub fn is_legacy_project(path: &Path) -> bool {
    has(path, &LEGACY)
}

/// Whether `path` is named as an object at sight. A `.json` is not: it may be anything, and one that holds a project opens as one.
pub fn is_object_source(path: &Path) -> bool {
    has(path, &[OBJECT, LEGACY_OBJECT])
}

/// The file name a dialog offers for `stem`: no path in it, and `.ext`.
pub fn file_name(stem: &str, ext: &str) -> String {
    format!("{}.{ext}", stem.replace(['/', '\\'], "-"))
}

/// `path` as typed in a save dialog: kept if it ends in one of `extensions`, else with the first.
pub fn named<S: AsRef<str>>(path: PathBuf, extensions: &[S]) -> PathBuf {
    match extensions.first() {
        Some(first) if !has(&path, extensions) => path.with_extension(first.as_ref()),
        _ => path,
    }
}

/// Check a prospective import against the destination without mutating it.
pub fn check_object(
    m: &crate::model::Model,
    definition: &serde_json::Value,
    materials: &serde_json::Value,
) -> Result<crate::object::ObjectDefinition, String> {
    checked_object(m, definition, materials).map(|(f, _)| f)
}

/// Add the actual output of native validation to the inventory. GDL can
/// declare several alternatives yet draw nothing at the initial settings.
/// Do not count projected edges as an authored plan, or infer IFC parity.
pub fn check_library_entry(
    m: &crate::model::Model,
    entry: &mut serde_json::Value,
    materials: &serde_json::Value,
) -> Result<crate::object::ObjectDefinition, String> {
    use serde_json::json;
    let (f, (pieces, marks)) = checked_object(m, &entry["definition"], materials)?;
    if entry["features"].is_object() && entry["features"]["materials"] != "native" && f.adaptive.is_none() {
        let hidden_model = pieces == 0 && entry["features"]["model"]["forms"].as_u64().unwrap_or_default() > 0;
        let hidden_plan = marks == 0 && entry["features"]["plan"]["symbols"].as_u64().unwrap_or_default() > 0;
        entry["features"]["initial"] = json!({"variant":f.types.keys().next(),"pieces":pieces,"marks":marks});
        if hidden_model {
            entry["features"]["section"] = json!("no_initial_body");
        }
        if hidden_model || hidden_plan {
            if let Some(issues) = entry["issues"].as_array_mut() {
                if hidden_model {
                    issues.insert(0, json!("No solid at the initial parameter values. Check visibility and detail options before export."));
                }
                if hidden_plan {
                    issues.insert(0, json!("No plan symbol at the initial parameter values. Check visibility and detail options."));
                }
            }
            if pieces == 0 && marks == 0 && entry["status"] == "converted" {
                entry["status"] = json!("partial");
            }
        }
    }
    Ok(f)
}

fn checked_object(
    m: &crate::model::Model,
    definition: &serde_json::Value,
    materials: &serde_json::Value,
) -> Result<(crate::object::ObjectDefinition, (usize, usize)), String> {
    use serde_json::Value;
    let mut fields = definition.as_object().cloned().ok_or("invalid object definition")?;
    let name = fields.remove("name").ok_or("missing object name")?;
    let name = name.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("empty object name")?;
    let f: crate::object::ObjectDefinition = serde_json::from_value(Value::Object(fields)).map_err(|e| e.to_string())?;
    let first = f.check_in(&|key| m.materials.contains_key(key) || materials.get(key).is_some(), &mut Vec::new(), &mut 0)?;
    for key in f.materials() {
        if let Some(data) = materials.get(key) {
            let entry: crate::favorites::MaterialEntry = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            if crate::favorites::MaterialEntry::of(m, key).is_some_and(|local| local != entry) {
                return Err(format!("conflicting material {key}"));
            }
            entry.check_against(m)?;
        }
    }
    if m.objects.get(name).is_some_and(|old| old.library_id != f.library_id)
        && (f.library_id.is_empty() || !m.objects.values().any(|old| old.library_id == f.library_id))
    {
        return Err(format!("another object already uses the name {name}"));
    }
    Ok((f, first))
}

/// Keep resource keys independent of the UI language, even in a translated project.
pub(crate) fn bundled_object(source: &str, language: crate::language::Language) -> Result<serde_json::Value, String> {
    bundled_with_materials(source, |key| language.word(key).to_owned())
}

fn bundled_with_materials(source: &str, resolve: impl Fn(&str) -> String) -> Result<serde_json::Value, String> {
    let mut def = openarchistudio_oas::decode(serde_json::from_str(source).map_err(|e| e.to_string())?)?;
    for p in def["parameters"].as_array_mut().ok_or("missing inputs")? {
        if p["kind"] == "material"
            && let Some(key) = p["value"].as_str()
        {
            p["value"] = serde_json::Value::String(resolve(key));
        }
    }
    Ok(def)
}

/// Optional native objects. No file reader is needed and no definition is added
/// to the project until the user accepts the selection.
pub fn starter_collection(m: &crate::model::Model) -> Result<serde_json::Value, String> {
    use serde_json::json;
    macro_rules! sources {
        ($($path:literal),+ $(,)?) => {
            [$(($path, include_str!(concat!("../../../tools/object-library/", $path)))),+]
        };
    }
    let sources = sources![
        "catalog/angle-section.oas",
        "catalog/axis-tag.oas",
        "catalog/drawing-frame.oas",
        "catalog/guard-panel.oas",
        "catalog/parking-car.oas",
        "catalog/room-card.oas",
        "catalog/service-unit.oas",
        "catalog/site-tree.oas",
        "catalog/standing-figure.oas",
        "residential/bypass-door.oas",
        "residential/dining-chair.oas",
        "residential/entry-wardrobe.oas",
        "residential/linear-light.oas",
        "residential/paired-door.oas",
        "residential/platform-bed.oas",
        "residential/three-drawers.oas",
        "residential/triple-pane.oas",
        "residential/twin-pane.oas",
        "residential/wall-basin.oas",
        "residential/wall-wc.oas",
    ];
    let mut entries = Vec::with_capacity(sources.len());
    for (path, source) in sources {
        // Changing the drawing language leaves existing project materials in their original language.
        let def = bundled_with_materials(source, |key| {
            let preferred = m.language.word(key);
            if m.materials.contains_key(preferred) {
                return preferred.to_owned();
            }
            let mut candidates = crate::language::Language::ALL
                .into_iter()
                .map(|language| language.word(key))
                .filter(|name| m.materials.contains_key(*name));
            // Let validation report a missing material rather than guessing between distinct matches.
            match candidates.next() {
                Some(name) if candidates.all(|other| other == name) => name,
                _ => preferred,
            }
            .to_owned()
        })
        .map_err(|e| format!("{path}: {e}"))?;
        entries.push(json!({"path":path,"status":"converted","issues":[],"name":def["name"],"guid":def["library_id"],"definition":def}));
    }
    Ok(json!({"summary":{"objects":entries.len(),"placeable":entries.len()},"entries":entries}))
}
