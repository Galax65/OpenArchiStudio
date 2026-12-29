//! Native formats shared by project commands, both desktops and the library.

pub use openarchistudio_exchange::files::*;
use std::path::Path;
use std::path::PathBuf;

/// A project's, which Save As offers first.
pub const PROJECT: &str = "arch";

/// A project's backup, the recovery copy autosave keeps.
pub const BACKUP: &str = "barch";

pub const TEMPLATE: &str = "tarch";

pub const OBJECT: &str = "oas";

pub const PACKAGE: &str = "oaslib";

/// Shared pictures and style definitions.
pub const ASSETS: &str = "oasassets";

/// A technical standard of the project's, taken out to share or brought back (`standards.rs`).
pub const STANDARD: &str = "oasstd";

pub const PROJECTS: [&str; 3] = [PROJECT, TEMPLATE, BACKUP];

/// Native models and IFC files offered by the project and link dialogs.
pub const MODELS: [&str; 4] = [PROJECT, TEMPLATE, BACKUP, "ifc"];

/// Read-only imports. Neither format is offered by Save As or Link Model.
pub const ARCHICAD_PROJECTS: [&str; 2] = ["pln", "pla"];

/// What Save As offers: a project or a template.
pub const SAVED: [&str; 2] = [PROJECT, TEMPLATE];

pub const OBJECT_SOURCES: [&str; 1] = [OBJECT];

pub fn is_object(path: &Path) -> bool {
    has(path, &[OBJECT])
}

pub fn object_source(name: &str, f: &crate::object::ObjectDefinition) -> Result<serde_json::Value, String> {
    let mut definition = serde_json::to_value(f).map_err(|e| e.to_string())?;
    definition["name"] = name.into();
    openarchistudio_oas::encode(definition)
}

/// A standalone editable definition must use the native OAS container.
pub fn decode_object(path: &Path, data: serde_json::Value) -> Result<serde_json::Value, String> {
    if !is_object(path) {
        return Err(format!("{}: expected an .oas object", path.display()));
    }
    openarchistudio_oas::decode(data)
}

fn has<S: AsRef<str>>(path: &Path, extensions: &[S]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x.as_ref())))
}

/// Projects, templates and recovery copies.
pub fn is_project(path: &Path) -> bool {
    has(path, &PROJECTS)
}

/// Another program's project, read as a new one (`engine::ProjectReader`).
pub fn is_archicad_project(path: &Path) -> bool {
    has(path, &ARCHICAD_PROJECTS)
}

pub(crate) fn check_model(path: &Path) -> Result<(), String> {
    if has(path, &MODELS) || is_archicad_project(path) {
        Ok(())
    } else {
        Err(format!("{}: expected .arch, .tarch, .barch, .pln, .pla or .ifc", path.display()))
    }
}

pub(crate) fn require_extension(path: &Path, extension: &str) -> Result<(), String> {
    if has(path, &[extension]) { Ok(()) } else { Err(format!("{}: expected .{extension}", path.display())) }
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
    let (mut f, (pieces, marks)) = checked_object(m, &entry["definition"], materials)?;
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
                if let Some(source) = f.library_source.as_mut() {
                    source.status = openarchistudio_oas::TransferStatus::Partial;
                    entry["definition"]["library_source"] = json!(source);
                    entry["library_source"] = json!(source);
                }
            }
        }
    }
    Ok(f)
}

/// Validation builds the pieces and plan marks for every variant. Keep those
/// workers separate from the renderer, shared across scans and previews.
fn library_check_pool() -> Option<&'static rayon::ThreadPool> {
    use std::sync::OnceLock;
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let workers = openarchistudio_oas::library_parallelism();
        if workers < 2 {
            return None;
        }
        rayon::ThreadPoolBuilder::new().num_threads(workers).thread_name(|i| format!("object-check-{i}")).build().ok()
    })
    .as_ref()
}

/// Check disjoint rows against one read-only project and material set.
/// Deliver results on the calling thread, in source order, including rows
/// with no definition. The caller discards the inventory on cancellation or
/// error. Only one decoded definition per worker is retained between batches.
pub fn check_library_entries(
    m: &crate::model::Model,
    entries: &mut [serde_json::Value],
    materials: &serde_json::Value,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    mut visit: impl FnMut(&mut serde_json::Value, Option<Result<crate::object::ObjectDefinition, String>>) -> Result<(), String>,
) -> Result<(), String> {
    use rayon::prelude::*;
    let running = || {
        if cancel.is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed)) { Err("cancelled".to_owned()) } else { Ok(()) }
    };
    running()?;
    let check =
        |row: &mut serde_json::Value| running().map(|()| row.get("definition").is_some().then(|| check_library_entry(m, row, materials)));
    let pool = entries.iter().filter(|row| row.get("definition").is_some()).nth(1).and_then(|_| library_check_pool());
    let Some(pool) = pool else {
        for row in entries {
            let result = check(row)?;
            running()?;
            visit(row, result)?;
        }
        return Ok(());
    };
    let mut results = Vec::new();
    for batch in entries.chunks_mut(pool.current_num_threads()) {
        running()?;
        pool.install(|| batch.par_iter_mut().map(check).collect_into_vec(&mut results));
        for (row, result) in batch.iter_mut().zip(results.drain(..)) {
            running()?;
            visit(row, result?)?;
        }
    }
    Ok(())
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
