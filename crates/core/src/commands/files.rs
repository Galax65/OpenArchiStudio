//! The project's file: new, open, save, links, assets, export, undo and redo.

use super::*;

/// Project and object files this large or larger (a project's JSON, inflated) are refused when nothing measures memory
/// (`memory.rs`): about 8 GB to read. The annotated 100-storey reference tower is about 340 MB of JSON.
pub(super) const MAX_FILE: u64 = 1 << 30;

/// IFC files this large or larger are refused when nothing measures memory. Reading one peaks at about 12 to 14 times its size
/// ([`memory::IFC`]), so one just under 512 MiB stays under about 8 GB.
pub(super) const MAX_IFC: u64 = 512 << 20;

/// Files of `extension` (in lower case) this large or larger are refused by `open` when nothing measures memory: an IFC file at
/// [`MAX_IFC`], a project at [`MAX_FILE`]. With a meter, what the machine has free is the limit ([`memory::Budget`]).
pub(super) fn max_file(extension: &str) -> u64 {
    if extension == "ifc" { MAX_IFC } else { MAX_FILE }
}

pub(super) fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub(crate) fn story_settings(p: &Value) -> Result<crate::model::StorySettings, String> {
    use crate::model::StorySettings;
    let mut stories = StorySettings::default();
    if let Some(count) = p.get("story_count") {
        stories.count = count
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| StorySettings::COUNT.contains(n))
            .ok_or("story_count must be an integer from 1 to 100")?;
    }
    if let Some(height) = p.get("story_height") {
        stories.height = height
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| StorySettings::HEIGHT.contains(n))
            .ok_or("story_height must be from 100 to 100000 mm")?;
    }
    Ok(stories)
}

pub(super) fn new(s: &mut Session, p: &Value) -> R {
    let c = "new";
    let stories = story_settings(p).map_err(|e| bad(c, e))?;
    let language = match string(c, p, "language")? {
        Some(code) => Some(language_param(c, &code)?),
        None => None,
    };
    // With a file, `new` starts a project on disk (`new_at`); without one it stays a project with no file until it is saved.
    let file = match (string(c, p, "file")?, string(c, p, "path")?) {
        (Some(file), Some(path)) if file != path => {
            return Err(bad(c, "give `file` or `path`, not both; they name the same file"));
        }
        (Some(file), _) | (None, Some(file)) => Some(file),
        (None, None) => None,
    };
    if let Some(file) = file {
        let name = string(c, p, "name")?;
        return new_at(s, Path::new(&file), name.as_deref(), flag(c, p, "overwrite")?, flag(c, p, "discard_current")?, language, stories);
    }
    let language = language.unwrap_or(Language::English);
    let name = string(c, p, "name")?.unwrap_or_else(|| language.word("Project").into());
    s.reset(Model::with_stories(&name, language, stories), None);
    Ok(json!({"name": name, "language": language.code()}))
}

/// `new` as a project file: an empty project written to `file` atomically, and taken as the session's own only once it is there.
/// Before replacing the current project, one with unsaved changes is saved to its own file; one that has never been saved is
/// refused unless `discard_current`.
pub(crate) fn new_at(
    s: &mut Session,
    file: &Path,
    name: Option<&str>,
    overwrite: bool,
    discard_current: bool,
    language: Option<Language>,
    stories: crate::model::StorySettings,
) -> R {
    let c = "new";
    if ext(file) != crate::files::PROJECT {
        return Err(bad(c, format!("{}: a project is .arch. Use `save` to create a template.", file.display())));
    }
    if file.exists() && !overwrite {
        return Err(bad(c, format!("{} exists; pass overwrite: true", file.display())));
    }
    // A folder that isn't there cannot be written to: say so before the current project is auto-saved for nothing.
    if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.is_dir()
    {
        return Err(bad(c, format!("{}: No such file or directory", file.display())));
    }
    let saved_current = if discard_current { None } else { auto_save_current(s, c)? };
    let language = language.unwrap_or(s.model.language);
    let name = name
        .map(str::to_string)
        .or_else(|| file.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| language.word("Project").into());
    let model = Model::with_stories(&name, language, stories);
    write_project(&model, c, &Value::Null, file)?;
    s.reset(model, Some(file.to_path_buf()));
    s.mark_saved();
    Ok(json!({"path": file, "name": name, "saved_current": saved_current}))
}

/// `open` with the current project saved first when it changed: the narrow path an agent takes to replace the project, and
/// what the `open` command now does. A file that cannot be read leaves the current project as it was (and, if it was auto-saved,
/// saved with its changes).
pub(crate) fn open_at(s: &mut Session, file: &Path, discard_current: bool, p: &Value) -> R {
    let c = "open";
    let saved_current = if discard_current { None } else { auto_save_current(s, c)? };
    let mut params = p.clone();
    if let Some(o) = params.as_object_mut() {
        o.insert("path".into(), json!(file.to_string_lossy()));
    }
    let reply = open_file(s, &params)?;
    let mut reply = with_links(s, reply);
    // The baseline follows reloaded links. A read-only import starts an unsaved project.
    if crate::files::is_archicad_project(file) {
        s.mark_unsaved();
    } else {
        s.mark_saved();
    }
    reply["saved_current"] = saved_current.map_or(Value::Null, |path| json!(path));
    Ok(reply)
}

/// Save `s` to its own file when it changed, before a project-replacing action. A project that has never been saved cannot be
/// auto-saved: the caller decides whether to refuse. The path is the session's own, never the file about to be opened.
pub(super) fn auto_save_current(s: &mut Session, action: &str) -> Result<Option<PathBuf>, String> {
    if !s.dirty() {
        return Ok(None);
    }
    let Some(path) = s.path.clone() else {
        return Err(format!("{action}: the current project has never been saved; save it first or pass discard_current: true"));
    };
    save_at(s, Some(&path), &json!({})).map_err(|e| {
        let why = e.strip_prefix("save: ").unwrap_or(&e);
        let then = if action == "open" { "the project was not opened" } else { "the new project was not created" };
        format!("{action}: could not save {why}; {then}")
    })?;
    s.mark_saved();
    Ok(Some(path))
}

impl Session {
    /// Save the project to its own file when it changed, before a project-replacing action such as opening another project.
    /// `action` names the action in an error; a project that has never been saved is refused.
    pub fn auto_save_current(&mut self, action: &str) -> Result<Option<PathBuf>, String> {
        auto_save_current(self, action)
    }
}

pub(super) fn language_param(c: &str, code: &str) -> Result<Language, String> {
    let codes = Language::ALL.map(Language::code).join(", ");
    Language::from_code(code).ok_or_else(|| bad(c, format!("`{code}` is no language here; use one of {codes}")))
}

pub(super) fn language(s: &mut Session, p: &Value) -> R {
    let c = "language";
    if let Some(code) = string(c, p, "code")? {
        let l = language_param(c, &code)?;
        if l != s.model.language {
            s.model_mut().language = l;
        }
    }
    Ok(json!({"language": s.model.language.code()}))
}

/// The most fields `open` names as left out of a file; it says how many there were in all.
pub(super) const MAX_LEFT_OUT: usize = 100;

pub(super) fn open(s: &mut Session, p: &Value) -> R {
    let c = "open";
    let file = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    open_at(s, &file, flag(c, p, "discard_current")?, p)
}

/// `reply` of an open, with the links that couldn't be read once the project is read.
pub(super) fn with_links(s: &mut Session, mut reply: Value) -> Value {
    let failed = relink(s);
    if !failed.is_empty() {
        reply["links_not_loaded"] = json!(failed);
    }
    let failed = relink_cads(s);
    if !failed.is_empty() {
        reply["cads_not_reloaded"] = json!(failed);
    }
    let failed = reindex(s);
    if !failed.is_empty() {
        reply["clouds_not_indexed"] = json!(failed);
    }
    reply
}

/// `ifc_survey`: what an IFC file holds, counted (`survey.rs`).
pub(super) fn ifc_survey(_s: &mut Session, p: &Value) -> R {
    let c = "ifc_survey";
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    if ext(&path) != "ifc" {
        return Err(bad(c, "`path` is an .ifc file"));
    }
    let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    // Held to the memory the machine has free, where the app measures it; else to a fixed size, as `open` is.
    let budget = match memory::Budget::start(size, memory::IFC) {
        Ok(Some(budget)) => budget,
        Ok(None) => {
            if size >= MAX_IFC {
                return Err(bad(c, format!("{} is too large ({size} bytes; `ifc_survey` takes one under {MAX_IFC})", path.display())));
            }
            memory::Budget::none()
        }
        Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
    };
    let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    let file = crate::step::parse_within(&bytes, &budget).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    Ok(crate::survey::of(&file, &bytes))
}

fn read_archicad(s: &Session, path: &Path, command: &str) -> Result<(Arc<Model>, Value), String> {
    let read = s.project_reader.ok_or_else(|| bad(command, "this build has no Archicad project reader"))?;
    let imported = read(path, s.progress.clone().unwrap_or_default(), s.library_reader)?;
    let mut counts = BTreeMap::<&str, usize>::new();
    for element in imported.model.elements.values() {
        *counts.entry(element.category()).or_default() += 1;
    }
    let start = imported.start.and_then(|g| imported.model.elements.id(g));
    let reply = json!({"path": path, "name": imported.model.name, "start": start, "format": ext(path).to_ascii_uppercase(), "elements": counts,
        "proxies": imported.proxies, "skipped_drawings": imported.skipped_drawings,
        "skipped_elements": imported.skipped_elements, "compatibility": imported.compatibility});
    Ok((imported.model, reply))
}

/// `open`, but for what its links read.
pub(super) fn open_file(s: &mut Session, p: &Value) -> R {
    let c = "open";
    let path = PathBuf::from(string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?);
    crate::files::check_model(&path).map_err(|e| bad(c, e))?;
    // A template opens as a new project without a path.
    let template = match p.get("as_template") {
        v if absent(v) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`as_template` is true or false, not {v}"))),
        None => false,
    } || ext(&path) == crate::files::TEMPLATE;
    let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    let ifc = ext(&path) == "ifc";
    if crate::files::is_archicad_project(&path) {
        let (model, reply) = read_archicad(s, &path, c)?;
        s.reset_shared(model, None);
        return Ok(reply);
    }
    // Held to the memory the machine has free, where the app measures it; else to a fixed size.
    let budget = match memory::Budget::start(size, if ifc { memory::IFC } else { memory::PROJECT }) {
        Ok(Some(budget)) => budget,
        Ok(None) => {
            let most = max_file(&ext(&path));
            if size >= most {
                return Err(bad(c, format!("{} is too large ({size} bytes; `open` takes one under {most})", path.display())));
            }
            memory::Budget::none()
        }
        Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
    };
    let progress = s.progress.clone();
    let stage = |name: &'static str| {
        if let Some(p) = &progress {
            p.stage(name, 0);
        }
    };
    let budget = budget.watched(progress.clone());
    // IFC comes in as a new project: saving it asks where.
    if ifc {
        stage(ui_msg!("Reading the file"));
        let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let stem = path.file_stem().map_or_else(|| "Project".into(), |s| s.to_string_lossy().into_owned());
        // What the file's GUIDs are seeded from is worked out on another core as the file is read.
        let (file, seed) = rayon::join(|| crate::step::parse_within(&bytes, &budget), || crate::import::seed(&bytes));
        let file = file.map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        // The text is freed before the model is built from it, so the two are not both held at the peak.
        drop(bytes);
        let i = crate::import::from_step(file, &stem, seed, &budget).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for e in i.model.elements.values() {
            *counts.entry(e.category()).or_default() += 1;
        }
        // What came in as generic components, of the IFC classes OpenArchiStudio has no element for.
        let generic = i
            .model
            .elements
            .values()
            .filter(|e| matches!(e, Element::Component(c) if i.model.objects.get(&c.object).is_some_and(|f| f.remembered().is_some())))
            .count();
        let reply = json!({"path": path, "name": i.model.name, "format": i.schema, "elements": counts, "generic": generic,
            "skipped": i.skipped, "moved": i.moved});
        s.reset(i.model, None);
        return Ok(reply);
    }
    if let Some(p) = &progress {
        p.phase(ui_msg!("Reading the file"), 0, 0, 0);
        p.check().map_err(|e| bad(c, e))?;
    }
    let bytes = std::fs::read(&path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    let derived = (!s.no_files && !template && s.central_root.is_none() && progress.is_some() && ext(&path) == "arch")
        .then(|| crate::view3d::cache::Project::for_bytes(&bytes))
        .flatten();
    let mut start = std::time::Instant::now();
    let mut timed = |step: &str| {
        if std::env::var("OPENARCHISTUDIO_GPU_PROFILE").is_ok_and(|v| v == "1") {
            eprintln!("profile: project {step} {:.2} ms", start.elapsed().as_secs_f64() * 1000.);
            start = std::time::Instant::now();
        }
    };
    // A project in its container takes what its JSON does: held to the memory there is for that, or to the fixed size.
    let inflated = crate::project_file::is_zip(&bytes).then(|| crate::project_file::inflated_size(&bytes)).flatten();
    let budget = match inflated {
        Some(json) => match memory::Budget::start(json, memory::PROJECT) {
            Ok(Some(b)) => b,
            Ok(None) if json >= MAX_FILE => {
                return Err(bad(c, format!("{} is too large ({json} bytes of JSON; `open` takes one under {MAX_FILE})", path.display())));
            }
            Ok(None) => memory::Budget::none(),
            Err(e) => return Err(bad(c, format!("{}: {e}", path.display()))),
        },
        None => budget,
    };
    let budget = budget.watched(progress.clone());
    let most = budget.left().unwrap_or(MAX_FILE);
    if let Some(p) = &progress {
        p.phase(ui_msg!("Unpacking the project"), 0, 2, 2);
        p.check().map_err(|e| bad(c, e))?;
    }
    let (text, images) = crate::project_file::unpack_parts(bytes, most)
        .map_err(|e| bad(c, format!("{} is not an OpenArchiStudio project: {e}", path.display())))?;
    let inputs = derived.as_ref().and_then(|store| store.inputs());
    let (mut m, left_out) = Model::read_snapshot(&text, images, &budget, inputs.is_some()).map_err(|e| match budget.check() {
        Ok(()) => bad(c, format!("{} is not an OpenArchiStudio project: {e}", path.display())),
        Err(_) => bad(c, format!("{}: {e}", path.display())),
    })?;
    drop(text);
    timed("decode");
    m.adopt_materials();
    // A project parameter named as a phase or a design option is held under is from before they were: it keeps its values, renamed.
    let mut renamed = BTreeMap::new();
    if m.parameters.keys().any(|n| phasing::reserved(n) || paint::reserved(n) || massing::reserved(n)) {
        let mut t = Session::new();
        t.model = Arc::new(m);
        let olds: Vec<String> =
            t.model.parameters.keys().filter(|n| phasing::reserved(n) || paint::reserved(n) || massing::reserved(n)).cloned().collect();
        for old in olds {
            let new = (1..)
                .map(|i| if i == 1 { format!("{old} Parameter") } else { format!("{old} Parameter {i}") })
                .find(|n| !t.model.parameters.contains_key(n))
                .unwrap_or_default();
            parameter(&mut t, &json!({"name": old, "rename": new})).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
            renamed.insert(old, new);
        }
        m = Arc::unwrap_or_clone(t.model);
    }
    budget.check().map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    if let Some(p) = &progress {
        p.phase(ui_msg!("Checking the model"), m.elements.len() as u64, 20, 99);
    }
    m.resolve();
    m.sync_library();
    let repairs = m.repair_line_patterns();
    // The window says these too; the terminal gets them as well, for a bug report pasted from there.
    for w in &repairs {
        eprintln!("{}: {w}", path.display());
    }
    // Resolving IDs and settling object origins can change where hosted
    // parts belong. Check their final positions before sharing the model.
    m.settle_hosts(None);
    m.settle_work_planes();
    timed("resolve");
    let derived = derived.filter(|_| left_out.is_empty() && renamed.is_empty() && repairs.is_empty());
    let known = inputs.filter(|_| derived.is_some()).and_then(|memo| memo.apply(&m));
    m.check_with_progress(budget.progress()).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    timed("validation");
    let image_warnings = if s.no_files || s.central_root.is_some() {
        Vec::new()
    } else {
        m.load_linked_images(&path, &budget).map_err(|e| bad(c, format!("{}: {e}", path.display())))?
    };
    budget.check().map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    if let Some(p) = &progress {
        p.phase(ui_msg!("Finalizing the project"), 0, 99, 99);
    }
    let name = m.name.clone();
    s.reset_shared(Arc::new(m), (!template).then(|| path.clone()));
    let mut reply = json!({"path": path, "name": name});
    if !left_out.is_empty() {
        s.incomplete_source = Some(path.clone());
    }
    if template {
        reply["template"] = json!(true);
    }
    // A formula saying a name its object lacks, which this OpenArchiStudio refuses a command making: the file opens, saying so.
    let mut warnings: Vec<String> = repairs;
    warnings.extend(image_warnings);
    if let Some(store) = &derived {
        store.bind(&s.model);
    }
    if let Some(names) = known {
        warnings.extend(names);
    } else {
        let first = warnings.len();
        let definitions: Vec<_> = s.model.objects.iter().collect();
        let names = |&(n, f): &(&String, &crate::object::ObjectDefinition)| {
            f.unknown_names().into_iter().map(|w| format!("object `{n}`: {w}")).collect::<Vec<_>>()
        };
        if let Some(pool) = (definitions.len() >= 16).then(crate::view3d::render_pool).flatten() {
            use rayon::prelude::*;
            warnings.extend(pool.install(|| definitions.par_iter().map(names).collect::<Vec<_>>()).into_iter().flatten());
        } else {
            warnings.extend(definitions.iter().flat_map(names));
        }
        if let Some(store) = derived {
            store.remember_inputs(&s.model, warnings[first..].to_vec());
        }
    }
    timed("diagnostics");
    if !warnings.is_empty() {
        reply["warnings"] = json!(warnings);
    }
    if !renamed.is_empty() {
        reply["renamed"] = json!(renamed);
    }
    if !left_out.is_empty() {
        // A hostile file may name a million keys: the reply lists the first few and counts them all.
        reply["left_out"] = json!(left_out.iter().take(MAX_LEFT_OUT).collect::<Vec<_>>());
        reply["left_out_count"] = json!(left_out.len());
    }
    Ok(reply)
}

pub(super) fn select_by_id(s: &mut Session, p: &Value) -> R {
    let c = "select_by_id";
    let text = match p.get("text") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(a)) if a.len() <= crate::inquiry::MAX_NAMES => {
            a.iter().map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)).collect::<Vec<_>>().join(" ")
        }
        _ => return Err(bad(c, "`text`, the ids, GUIDs or IFC GlobalIds to find, is required")),
    };
    let found = crate::inquiry::find(&s.model, &text);
    let shown = crate::inquiry::shown(&s.model, &found.ids);
    Ok(json!({
        "ids": found.ids,
        "library": found.library,
        "missing": found.missing,
        "plan": shown.map(|(level, _)| level),
        "extent": shown.map(|(_, [lo, hi])| [micron(lo), micron(hi)]),
    }))
}

pub(super) fn select_instances(s: &mut Session, p: &Value) -> R {
    let c = "select_instances";
    let m = &s.model;
    let limit = m.elements.len().max(MAX_POINTS);
    let explicit = ["category", "type", "object", "variant"].iter().any(|key| !absent(p.get(key)));
    let types = if explicit {
        if !absent(p.get("ids")) || !absent(p.get("id")) {
            return Err(bad(c, "give selected ids or a library type, not both"));
        }
        let entry = entry_of(c, m, p)?;
        if !matches!(entry.0, LibKind::Type(_) | LibKind::ObjectVariant | LibKind::GridType) {
            return Err(bad(c, "give a variant as well as its object"));
        }
        BTreeSet::from([entry])
    } else {
        let ids = ids_param_with_limit(c, m, p, limit)?;
        let types: BTreeSet<_> = ids.iter().filter_map(|id| m.elements.get(*id)).filter_map(crate::selection::instance_type).collect();
        if types.is_empty() {
            return Err(bad(c, "select an element that has a type first"));
        }
        types
    };
    let within = match p.get("within") {
        None | Some(Value::Null) => None,
        Some(v) => Some(ids_param_with_limit(c, m, &json!({"ids": v}), limit)?),
    };
    Ok(json!({"ids": crate::selection::instances(m, &types, within.as_deref())}))
}

pub(super) fn find_select(s: &mut Session, p: &Value) -> R {
    use crate::selection::{self, Criteria};
    let c = "find_select";
    let m = &s.model;
    let fields = flag(c, p, "fields")?;
    let choices = string(c, p, "choices")?;
    let sample = p.get("sample").filter(|v| !v.is_null()).map(|v| element_id(c, m, v)).transpose()?;
    let criteria = p
        .get("criteria")
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value::<Criteria>(v.clone()).map_err(|why| bad(c, why.to_string())))
        .transpose()?;
    if criteria.is_none() && !fields && choices.is_none() && sample.is_none() {
        return Err(bad(c, "give criteria or request fields, choices or a sample"));
    }
    let within = match p.get("within") {
        None | Some(Value::Null) => None,
        Some(v) => Some(ids_param_with_limit(c, m, &json!({"ids": v}), m.elements.len().max(MAX_POINTS))?),
    };
    let mut reply = json!({});
    if fields {
        let list = within.as_deref().map_or_else(|| selection::all_criteria_fields(m), |ids| selection::criteria_fields(m, ids));
        reply["fields"] = json!(list.into_iter().map(|(name, kind)| json!({"name": name, "kind": kind})).collect::<Vec<_>>());
    }
    if let Some(id) = sample {
        let names = match &criteria {
            Some(criteria) => criteria.rules.iter().map(|rule| rule.field.clone()).collect::<Vec<_>>(),
            None => selection::criteria_fields(m, &[id]).into_iter().map(|(name, _)| name).collect(),
        };
        reply["sample"] = json!(selection::samples(m, id, names.iter().map(String::as_str)));
    }
    if criteria.is_some() || choices.is_some() {
        let ids = within.unwrap_or_else(|| m.elements.keys().copied().collect());
        if let Some(criteria) = criteria {
            reply["ids"] = json!(selection::matching(m, &ids, &criteria).map_err(|why| bad(c, why))?);
        }
        if let Some(field) = choices {
            reply["choices"] = json!(selection::choices(m, &ids, &field));
        }
    }
    Ok(reply)
}

pub(super) fn filter_selection(s: &mut Session, p: &Value) -> R {
    let c = "filter_selection";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let fields = crate::selection::common(m, &ids);
    let by = string(c, p, "by")?.unwrap_or_else(|| crate::selection::CATEGORY.into());
    if !fields.iter().any(|(n, _)| *n == by) {
        let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
        return Err(bad(c, format!("`{by}` isn't a parameter every element has; they share: {}", names.join(", "))));
    }
    let groups = crate::selection::groups(m, &ids, &by);
    let mut reply = json!({
        "by": by,
        "fields": fields.iter().map(|(n, _)| n).collect::<Vec<_>>(),
        "groups": groups.iter().map(|g| json!({"value": g.value, "count": g.ids.len(), "ids": g.ids})).collect::<Vec<_>>(),
    });
    match p.get("keep") {
        v if absent(v) => {}
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => {
            let keep = a
                .iter()
                .map(|v| match v {
                    Value::String(t) if t.chars().count() <= MAX_TEXT => Ok(t.clone()),
                    v => Err(bad(c, format!("`keep` holds values as text of at most {MAX_TEXT} characters, got {v}"))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            reply["ids"] = json!(crate::selection::kept(m, &ids, &by, &keep));
        }
        Some(v) => return Err(bad(c, format!("`keep` must be a list of values, got {v}"))),
        None => {}
    }
    Ok(reply)
}

pub(super) fn library(s: &mut Session, p: &Value) -> R {
    let c = "library";
    let kind = string(c, p, "kind")?;
    let name = string(c, p, "name")?;
    let rows: Vec<Value> = s
        .model
        .library
        .entries()
        .filter(|(_, e)| kind.as_ref().is_none_or(|k| e.kind.to_string() == *k))
        .filter(|(_, e)| name.as_ref().is_none_or(|n| e.name == *n))
        .map(|(id, e)| json!({"id": id, "guid": e.guid, "kind": e.kind, "name": e.name}))
        .collect();
    // The parts: layers, an object's forms and symbols, each with its id and GUID.
    let parts: Vec<Value> = s
        .model
        .library
        .parts()
        .filter(|(_, x)| kind.as_ref().is_none_or(|k| x.what == k.as_str()))
        .filter(|(_, x)| name.as_ref().is_none_or(|n| x.owner == *n))
        .map(|(id, x)| json!({"id": id, "guid": x.guid, "kind": x.what, "of": x.of, "index": x.index}))
        .collect();
    Ok(json!({"count": rows.len(), "library": rows, "parts": parts}))
}

pub(super) fn ids_of(s: &mut Session, p: &Value) -> R {
    let c = "ids_of";
    let m = &s.model;
    let list = match (p.get("ids"), p.get("id")) {
        (Some(Value::Array(a)), _) if a.len() <= MAX_POINTS => a.clone(),
        (v, Some(one)) if absent(v) => vec![one.clone()],
        _ => return Err(bad(c, "`ids` [id or GUID, …] is required")),
    };
    // An element or a library entry, by id or GUID; a library entry's GUID comes as its name (`Session::execute`).
    let one = |v: &Value| {
        let word = v.as_str().map_or_else(|| v.to_string(), String::from);
        crate::inquiry::one(m, &word)
            .or_else(|| crate::inquiry::library(m, &word))
            .or_else(|| m.library.entries().find(|(_, e)| e.name == word).map(|(id, _)| id))
    };
    let ids =
        list.iter().map(|v| one(v).ok_or_else(|| bad(c, format!("no element or library entry {v}")))).collect::<Result<Vec<_>, _>>()?;
    let rows: Vec<Value> = ids
        .iter()
        .filter_map(|id| crate::inquiry::names(&s.model, *id))
        .map(|n| json!({"id": n.id, "guid": n.guid, "ifc": n.ifc, "category": n.category, "name": n.name}))
        .collect();
    Ok(json!({"elements": rows}))
}

pub(super) fn insert_from(s: &mut Session, p: &Value) -> R {
    let c = "insert";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?;
    // Read as `open` reads it, in a session of its own, or already read on another thread.
    let mut sources = crate::central::folder::files::ImportSources::default();
    let at = sources.source(s, &path)?;
    // The desktop hands us its background result. A local command can also
    // request this import directly, without enabling external readers for links.
    let (other, report) =
        if crate::files::is_archicad_project(&at) && s.central_root.is_none() && s.ready.as_ref().is_none_or(|(path, _)| path != &at) {
            let (model, report) = read_archicad(s, &at, c)?;
            (model, Some(report))
        } else {
            (read_for(s, at).map_err(|e| bad(c, e))?, None)
        };
    let ids: Vec<Id> = match p.get("ids") {
        v if absent(v) => Vec::new(),
        Some(_) => ids_param(c, &other, p)?,
        None => Vec::new(),
    };
    let same: BTreeSet<String> = match p.get("same_parameters") {
        v if absent(v) => BTreeSet::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| bad(c, "`same_parameters` is a list of parameters' names"))?,
        None => BTreeSet::new(),
    };
    let made = crate::insert::insert_with(s.model_mut(), &other, &ids, &same).map_err(|e| bad(c, e))?;
    let there: BTreeMap<String, Id> = made.ids.iter().map(|(a, b)| (a.to_string(), *b)).collect();
    let mut reply =
        json!({"ids": there, "copies": made.copies, "library": made.library, "left_out": made.left_out, "parameters": made.parameters});
    if let Some(report) = report {
        reply["source"] = report;
    }
    Ok(reply)
}

/// The project a link's `path` names, read as `open` reads it: its own links are not followed.
pub(super) fn read_link(s: &mut Session, path: &str) -> Result<Arc<Model>, String> {
    let mut sources = crate::central::folder::files::ImportSources::default();
    let full = if s.central_root.is_some() { sources.source(s, path)? } else { beside(s, path) };
    read_for(s, full)
}

/// The project at `full`: the session's [`ready`](Session::ready) one, if it was read from there, else read now.
pub(super) fn read_for(s: &mut Session, full: PathBuf) -> Result<Arc<Model>, String> {
    if s.ready.as_ref().is_some_and(|(at, _)| *at == full)
        && let Some((_, m)) = s.ready.take()
    {
        return Ok(m);
    }
    read_project(&full, None)
}

/// The project at `path` as a link or `insert` reads it: as `open` does, its own links not followed. `progress` says how far
/// the read has got and stops it on Cancel. A front end reads a big file so on a thread of its own and hands it to the command
/// in [`Session::ready`].
pub fn read_project(path: &Path, progress: Option<Arc<crate::progress::Progress>>) -> Result<Arc<Model>, String> {
    let mut other = Session::new();
    // Permission to open a linked project does not extend to its own sources.
    other.no_files = true;
    other.progress = progress;
    open_file(&mut other, &json!({"path": path})).map_err(|e| e.trim_start_matches("open: ").to_string())?;
    Ok(other.model)
}

/// What every link of the project reads, again; the links that couldn't be read, as `{name, error}`.
pub(super) fn relink(s: &mut Session) -> Vec<Value> {
    let links: Vec<(Id, String, String, bool)> = s
        .model
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Link(l) => Some((*id, l.name.clone(), l.path.clone(), l.unloaded)),
            _ => None,
        })
        .collect();
    // Each file once, and side by side: a project with four IFC links read them one after another, a third of a minute.
    let mut paths: Vec<String> = links.iter().filter(|l| !l.3).map(|l| l.2.clone()).collect();
    paths.sort();
    paths.dedup();
    let wanted: Vec<(String, PathBuf)> = paths.into_iter().map(|p| (p.clone(), beside(s, &p))).collect();
    let mut read: BTreeMap<String, Result<Arc<Model>, String>> = BTreeMap::new();
    // The one the front end read already, with its box.
    for (path, full) in &wanted {
        if s.ready.as_ref().is_some_and(|(at, _)| at == full)
            && let Some((_, m)) = s.ready.take()
        {
            read.insert(path.clone(), Ok(m));
        }
    }
    let rest: Vec<&(String, PathBuf)> = wanted.iter().filter(|(p, _)| !read.contains_key(p)).collect();
    let side_by_side = rest.len() > 1;
    let together: Vec<(String, Result<Arc<Model>, String>)> = if side_by_side {
        use rayon::prelude::*;
        rest.par_iter().map(|(p, full)| (p.clone(), read_project(full, None))).collect()
    } else {
        rest.iter().map(|(p, full)| (p.clone(), read_project(full, None))).collect()
    };
    for (path, r) in together {
        // What the memory couldn't hold beside the others is read again alone.
        let r = match r {
            Err(_) if side_by_side => wanted.iter().find(|(p, _)| *p == path).map_or(r, |(_, full)| read_project(full, None)),
            r => r,
        };
        read.insert(path, r);
    }
    let mut failed = Vec::new();
    for (_, name, path, unloaded) in links {
        if unloaded {
            Arc::make_mut(&mut s.model).loaded.remove(&path);
            continue;
        }
        match read.get(&path) {
            Some(Ok(m)) => {
                Arc::make_mut(&mut s.model).loaded.insert(path, Arc::clone(m));
            }
            Some(Err(error)) => {
                Arc::make_mut(&mut s.model).loaded.remove(&path);
                failed.push(json!({"name": name, "error": error}));
            }
            None => {
                Arc::make_mut(&mut s.model).loaded.remove(&path);
            }
        }
    }
    failed
}

pub(super) fn link_model(s: &mut Session, p: &Value) -> R {
    let c = "link";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required"))?;
    let other = read_link(s, &path).map_err(|e| bad(c, e))?;
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => Path::new(&path).file_stem().map_or_else(|| "Link".into(), |f| f.to_string_lossy().into_owned()),
    };
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let angle = num(c, p, "angle")?.unwrap_or(0.0);
    let by = match string(c, p, "by")? {
        None => crate::link::By::Manual,
        Some(b) => crate::link::By::parse(&b).ok_or_else(|| bad(c, format!("`by` is {}, not `{b}`", crate::link::By::NAMES)))?,
    };
    let location = name_param(c, p, "location")?;
    if let Some(l) = &location
        && other.site_named(l).is_none()
    {
        return Err(bad(c, format!("the linked project has no location `{l}`; it has {}", other.coordinates.names().join(", "))));
    }
    let elements = other.elements.len();
    let link =
        crate::model::Link { name: name.clone(), path: path.clone(), at, angle, by, location, raised: 0.0, placed: None, unloaded: false };
    let (placed, turned, raised) = crate::link::placement(&s.model, &link, &other);
    let mut reply = json!({"name": name, "elements": elements, "at": placed, "angle": turned, "raised": raised});
    let theirs = link.location.as_deref().and_then(|n| other.site_named(n)).unwrap_or(other.site());
    let scales = (s.model.site().scale, theirs.scale);
    if by == crate::link::By::Shared && (scales.0 - scales.1).abs() > 1e-9 {
        reply["warning"] = json!(format!(
            "its location's scale ({}) isn't this project's ({}): a link isn't scaled, so it stands by its origin and turn alone",
            scales.1, scales.0
        ));
    }
    let m = s.model_mut();
    let id = m.insert(Element::Link(link));
    m.loaded.insert(path, other);
    reply["id"] = json!(id);
    Ok(reply)
}

pub(super) fn reload(s: &mut Session, p: &Value) -> R {
    let c = "reload";
    let only = id_opt(c, p, "id")?;
    // One link names its file, which every instance of it reads; without one, every file a loaded link reads.
    let paths: Vec<String> = match only {
        Some(id) => match s.model.elements.get(id) {
            Some(Element::Link(l)) => vec![l.path.clone()],
            _ => return Err(bad(c, format!("element {id} is not a link"))),
        },
        None => {
            let mut paths: Vec<String> = Vec::new();
            for e in s.model.elements.values() {
                if let Element::Link(l) = e
                    && !l.unloaded
                    && !paths.contains(&l.path)
                {
                    paths.push(l.path.clone());
                }
            }
            paths
        }
    };
    let (mut reloaded, mut failed) = (Vec::new(), Vec::new());
    for path in paths {
        let names = link_names(s, &path);
        match read_link(s, &path) {
            Ok(other) => {
                let m = Arc::make_mut(&mut s.model);
                m.loaded.insert(path.clone(), other);
                let unloaded: Vec<Id> = m
                    .elements
                    .iter()
                    .filter(|(_, e)| matches!(e, Element::Link(l) if l.path == path && l.unloaded))
                    .map(|(id, _)| *id)
                    .collect();
                for id in unloaded {
                    if let Some(Element::Link(l)) = m.elements.get_mut(id) {
                        l.unloaded = false;
                    }
                }
                reloaded.extend(names);
            }
            Err(error) => failed.extend(names.into_iter().map(|name| json!({"name": name, "error": error}))),
        }
    }
    Ok(json!({"reloaded": reloaded, "failed": failed}))
}

/// The names of the links that read `path`, in id order.
pub(super) fn link_names(s: &Session, path: &str) -> Vec<String> {
    s.model
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Link(l) if l.path == path => Some(l.name.clone()),
            _ => None,
        })
        .collect()
}

/// Reload From, as Manage Links does: every link of the file link `id` reads, reading `path` in its place.
pub(super) fn reload_from(s: &mut Session, p: &Value) -> R {
    let c = "reload_from";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a link, is required"))?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the file to read in its place, is required"))?;
    let old = match s.model.elements.get(id) {
        Some(Element::Link(l)) => l.path.clone(),
        _ => return Err(bad(c, format!("element {id} is not a link"))),
    };
    let other = read_link(s, &path).map_err(|e| bad(c, e))?;
    let elements = other.elements.len();
    let names = link_names(s, &old);
    let m = s.model_mut();
    let ids: Vec<Id> = m.elements.iter().filter(|(_, e)| matches!(e, Element::Link(l) if l.path == old)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(Element::Link(l)) = m.elements.get_mut(id) {
            l.path.clone_from(&path);
            l.unloaded = false;
        }
    }
    m.loaded.remove(&old);
    m.loaded.insert(path.clone(), other);
    Ok(json!({"path": path, "links": names, "elements": elements}))
}

/// Unload, as Manage Links does: every link of the file link `id` reads stays where it stands, drawing nothing.
pub(super) fn unload(s: &mut Session, p: &Value) -> R {
    let c = "unload";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a link, is required"))?;
    let path = match s.model.elements.get(id) {
        Some(Element::Link(l)) => l.path.clone(),
        _ => return Err(bad(c, format!("element {id} is not a link"))),
    };
    let names = link_names(s, &path);
    let m = s.model_mut();
    let ids: Vec<Id> = m.elements.iter().filter(|(_, e)| matches!(e, Element::Link(l) if l.path == path)).map(|(id, _)| *id).collect();
    for id in ids {
        if let Some(Element::Link(l)) = m.elements.get_mut(id) {
            l.unloaded = true;
        }
    }
    m.loaded.remove(&path);
    Ok(json!({"unloaded": names, "path": path}))
}

pub(super) fn assets(s: &mut Session, p: &Value) -> R {
    let c = "assets";
    let kind = string(c, p, "kind")?;
    if let Some(k) = &kind
        && !crate::assets::KINDS.contains(&k.as_str())
    {
        return Err(bad(c, format!("`kind` is {}, not `{k}`", crate::assets::KIND_NAMES)));
    }
    Ok(crate::assets::list(&s.model, kind.as_deref()))
}

/// Which assets an export or an import takes: by kind, a list of names or true for all of the kind; none named, every one.
pub(super) fn asset_selection(c: &str, p: &Value) -> Result<crate::assets_file::Selection, String> {
    let mut sel = crate::assets_file::Selection::new();
    for kind in crate::assets::KINDS {
        match p.get(kind) {
            v if absent(v) => {}
            Some(Value::Bool(true)) => {
                sel.insert(kind.to_string(), None);
            }
            Some(Value::Array(a)) if a.len() <= crate::assets_file::MAX_ASSETS => {
                let names: Option<BTreeSet<String>> = a.iter().map(|v| v.as_str().map(str::to_string)).collect();
                let names = names.ok_or_else(|| bad(c, format!("`{kind}` lists names, or is true for all of them")))?;
                sel.insert(kind.to_string(), Some(names));
            }
            Some(v) => return Err(bad(c, format!("`{kind}` lists names, or is true for all of them, not {v}"))),
            None => {}
        }
    }
    Ok(sel)
}

pub(super) fn delete_assets(s: &mut Session, p: &Value) -> R {
    let c = "delete_assets";
    let sel = asset_selection(c, p)?;
    let chosen: Vec<(String, String)> = sel
        .iter()
        .flat_map(|(kind, names)| match names {
            Some(n) => n.iter().map(|n| (kind.clone(), n.clone())).collect::<Vec<_>>(),
            None => crate::assets::names(&s.model, kind).into_iter().map(|n| (kind.clone(), n)).collect(),
        })
        .collect();
    if chosen.is_empty() {
        return Err(bad(c, format!("name the assets to delete, by kind: {}", crate::assets::KIND_NAMES)));
    }
    let done = crate::assets::delete(s.model_mut(), &chosen).map_err(|e| bad(c, e))?;
    Ok(json!({"deleted": done.iter().map(|(k, n)| json!({"kind": k, "name": n})).collect::<Vec<_>>()}))
}

pub(super) fn export_assets(s: &mut Session, p: &Value) -> R {
    let c = "export_assets";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .oasassets file to write, is required"))?;
    crate::files::require_extension(Path::new(&path), crate::files::ASSETS).map_err(|e| bad(c, e))?;
    let sel = asset_selection(c, p)?;
    for (kind, names) in &sel {
        let have = crate::assets::names(&s.model, kind);
        if let Some(missing) = names.iter().flatten().find(|n| !have.contains(n)) {
            return Err(bad(c, format!("the project has no {} named `{missing}`", kind.trim_end_matches('s').replace('_', " "))));
        }
    }
    let (bytes, counts) = crate::assets_file::export(&s.model, &sel).map_err(|e| bad(c, e))?;
    let full = beside(s, &path);
    crate::project_file::write(&full, &bytes).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let mut reply = json!({"path": full.to_string_lossy()});
    for (kind, n) in counts {
        reply[kind] = json!(n);
    }
    Ok(reply)
}

pub(super) fn import_assets(s: &mut Session, p: &Value) -> R {
    let c = "import_assets";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the .oasassets file to read, is required"))?;
    crate::files::require_extension(Path::new(&path), crate::files::ASSETS).map_err(|e| bad(c, e))?;
    let sel = asset_selection(c, p)?;
    let existing = match string(c, p, "existing")? {
        None => crate::assets_file::Existing::Skip,
        Some(e) => crate::assets_file::Existing::parse(&e)
            .ok_or_else(|| bad(c, format!("`existing` is {}, not `{e}`", crate::assets_file::Existing::NAMES)))?,
    };
    let full = beside(s, &path);
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if size > crate::assets_file::MAX_FILE {
        return Err(bad(c, format!("{} is {size} bytes; an assets file is up to {}", full.display(), crate::assets_file::MAX_FILE)));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let done = crate::assets_file::import(s.model_mut(), &bytes, &sel, existing).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    Ok(done.json())
}

pub(super) fn links(s: &mut Session, p: &Value) -> R {
    let c = "links";
    let kind = string(c, p, "kind")?;
    if let Some(k) = &kind
        && !crate::link::manage::KINDS.contains(&k.as_str())
    {
        return Err(bad(c, format!("`kind` is {}, not `{k}`", crate::link::manage::KIND_NAMES)));
    }
    Ok(crate::link::manage::list(&s.model, s.path.as_deref(), kind.as_deref()))
}

pub(super) fn save(s: &mut Session, p: &Value) -> R {
    let file = string("save", p, "path")?.map(PathBuf::from);
    save_at(s, file.as_deref(), p)
}

/// `save` to `file`, or to the session's own file where `file` is none (`path?` in the command), with `p`'s options
/// (`compress`, `ifc_origin`). A project file makes the session clean and sets its file; a template and an export are copies and
/// do not.
pub(crate) fn save_at(s: &mut Session, file: Option<&Path>, p: &Value) -> R {
    let c = "save";
    let path = match file {
        Some(file) => file.to_path_buf(),
        None => s.path.clone().ok_or_else(|| bad(c, "`path` is required: this project hasn't been saved yet"))?,
    };
    if s.incomplete_source.as_deref().is_some_and(|source| same_file(source, &path)) {
        return Err(bad(c, "Some project data could not be read. Save a new .arch file to keep the original."));
    }
    // A copy written as another file leaves the session with its own file; read-only agents may write that copy, never this one.
    if let Some(how) = s.read_only {
        let own = match s.path.as_deref() {
            Some(own) => same_file(own, &path),
            None => false,
        };
        if own {
            return Err(format!("`save` would write over the project's own file, {}: {how}", crate::engine::READ_ONLY));
        }
    }
    let format = ext(&path);
    if crate::files::is_archicad_project(&path) {
        return Err(bad(c, "Archicad PLN and PLA files are read-only. Save the project as an .arch file."));
    }
    let options = crate::export::Options { ifc_origin: ifc_origin(c, p)?, ..Default::default() };
    if format == "ifc" {
        save_through(s, c, "ifc4", &[None], &options, &path)?;
        return Ok(json!({"path": path, "format": "IFC4"}));
    }
    if format == "glb" {
        let out = crate::gltf::export(&s.seen()).map_err(|e| bad(c, e))?;
        std::fs::write(&path, &out.bytes).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        return Ok(json!({"path": path, "format": "glTF 2.0", "elements": out.nodes, "triangles": out.triangles}));
    }
    if format == "pdf" {
        // Every sheet that can be drawn, a page each on its own paper, in the order of their numbers.
        let seen = s.seen();
        let mut sheets: Vec<(&str, Id)> = seen
            .elements
            .iter()
            .filter_map(|(id, e)| match e {
                Element::Sheet(sh) if sh.paper().is_some() && sheet::draw(&seen, *id).is_some() => Some((sh.number.as_str(), *id)),
                _ => None,
            })
            .collect();
        if sheets.is_empty() {
            return Err(bad(c, "there are no sheets to print; make one with `sheet` and `place` views on it"));
        }
        sheets.sort_by(|a, b| a.0.cmp(b.0));
        let ids: Vec<Option<Id>> = sheets.iter().map(|(_, id)| Some(*id)).collect();
        let pages = save_through(s, c, "pdf", &ids, &options, &path)?;
        return Ok(json!({"path": path, "format": "PDF", "pages": pages}));
    }
    if matches!(format.as_str(), "svg" | "png") {
        let level = level_param(c, &s.model, &json!({}), "view")?;
        write_plan(&render::plan(&s.seen(), level, 1600, 1000), &path)?;
        return Ok(json!({"path": path, "format": format}));
    }
    if !crate::files::is_project(&path) {
        return Err(bad(c, "expected .arch, .tarch, .barch or a supported export format"));
    }
    let compressed = write_project(&s.model, c, p, &path)?;
    // A template is a copy for new projects to start from: the project still saves to its own file.
    if format == crate::files::TEMPLATE {
        return Ok(json!({"path": path, "format": crate::files::PROJECT, "compressed": compressed, "template": true}));
    }
    // A read-only session writes a copy: the file it writes is not the project's own, and its own stays unsaved.
    if s.read_only.is_none() {
        s.path = Some(path.clone());
        s.incomplete_source = None;
        s.mark_saved();
    }
    Ok(json!({"path": path, "format": crate::files::PROJECT, "compressed": compressed, "saved": true}))
}

/// Write a project atomically and report whether it was compressed.
pub(super) fn write_project(model: &Model, c: &str, p: &Value, path: &Path) -> Result<bool, String> {
    let model = crate::sheet::with_displayed_drawings(model).map_err(|why| bad(c, why))?;
    let compress = match p.get("compress") {
        None | Some(Value::Null) => ext(path) == crate::files::PROJECT,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`compress` is true or false, not {v}"))),
    };
    if compress {
        let bytes = model.to_project_archive().map_err(|e| bad(c, e))?;
        crate::project_file::write(path, &bytes).map_err(|e| bad(c, e))?;
    } else {
        let text = model.to_json().map_err(|e| bad(c, e))?;
        crate::autosave::atomic_write(path, &text).map_err(|e| bad(c, e))?;
    }
    if let Err(why) = model.remember_image_files(path) {
        eprintln!("{}: could not remember local image permissions: {why}", path.display());
    }
    Ok(compress)
}

/// `ifc_origin`: where an IFC file's coordinates have their origin; internal where it isn't given.
pub(super) fn ifc_origin(c: &str, p: &Value) -> Result<crate::ifc::Origin, String> {
    match string(c, p, "ifc_origin")? {
        None => Ok(crate::ifc::Origin::Internal),
        Some(o) => crate::ifc::Origin::parse(&o).ok_or_else(|| bad(c, format!("`ifc_origin` is {}, not `{o}`", crate::ifc::Origin::NAMES))),
    }
}

pub(super) fn output_images(s: &Session, views: impl IntoIterator<Item = Guid>) -> Arc<Model> {
    if s.can_prepare_drawings() { s.model.drawing_images(views, s.path.as_deref(), &|| false).0 } else { Arc::clone(&s.model) }
}

/// `ids` (none: the project) written as the registry's `format` to the one file at `path`, as `save` writes its exports: the
/// number of sources written.
pub(super) fn save_through(
    s: &Session,
    c: &str,
    format: &str,
    ids: &[Option<Id>],
    options: &crate::export::Options,
    path: &Path,
) -> Result<usize, String> {
    let f = s.exports.find(format).map_err(|e| bad(c, e))?.clone();
    let model = output_images(s, ids.iter().flatten().map(|id| s.model.guid(*id)));
    let seen = if Arc::ptr_eq(&model, &s.model) { s.seen() } else { crate::link::seen(&model) };
    let prepared = ids
        .iter()
        .map(|id| crate::export::prepare_for(&model, &seen, *id, f.as_ref()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| bad(c, e))?;
    let out = f.write(&prepared, options, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    let [out] = out.as_slice() else {
        return Err(bad(c, format!("{} made {} files where one was asked for", f.label(), out.len())));
    };
    std::fs::write(path, &out.bytes).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    Ok(prepared.len())
}

/// What `export` is asked to export: an element by id or GUID, a view by name, a sheet by number; none or `project`, the
/// project.
pub(super) fn export_source(c: &str, m: &Model, v: &Value) -> Result<Option<Id>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) if s.eq_ignore_ascii_case("project") => Ok(None),
        Value::String(s) if Guid::parse(s).is_none() => m
            .view_named(s)
            .or_else(|| m.elements.iter().find_map(|(id, e)| matches!(e, Element::Sheet(sh) if sh.number == *s).then_some(*id)))
            .map(Some)
            .ok_or_else(|| bad(c, format!("there's no view or sheet `{s}`"))),
        v => {
            let g: Guid = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`{v}` isn't a view, a sheet or `project`")))?;
            m.elements.id(g).map(Some).ok_or_else(|| bad(c, format!("there's no element {v}")))
        }
    }
}

pub(super) fn export(s: &mut Session, p: &Value) -> R {
    let c = "export";
    let m = &s.model;
    let format = string(c, p, "format")?.ok_or_else(|| bad(c, "`format` is required: an id or an extension from `export_formats`"))?;
    let format = s.exports.find(&format).map_err(|e| bad(c, e))?.id().to_string();
    let mut sources = Vec::new();
    let set = name_param(c, p, "print_set")?;
    match (p.get("view"), p.get("views")) {
        _ if set.is_some() && (!absent(p.get("view")) || !absent(p.get("views"))) => {
            return Err(bad(c, "give `print_set`, `view` or `views`, one of them"));
        }
        _ if set.is_some() => {
            let name = set.unwrap_or_default();
            let set = m.print_sets.get(&name).ok_or_else(|| bad(c, format!("there's no print set `{name}`")))?;
            sources.extend(set.views.iter().filter_map(|g| m.elements.id(*g)).map(Some));
            if sources.is_empty() {
                return Err(bad(c, format!("print set `{name}` holds no views")));
            }
        }
        (Some(v), Some(vs)) if !v.is_null() && !vs.is_null() => return Err(bad(c, "give `view` or `views`, not both")),
        (_, Some(Value::Array(vs))) => {
            if vs.is_empty() || vs.len() > 10_000 {
                return Err(bad(c, "`views` is a list of 1 to 10000 views and sheets"));
            }
            for v in vs {
                sources.push(export_source(c, m, v)?);
            }
        }
        (_, Some(v)) if !v.is_null() => return Err(bad(c, format!("`views` is a list, not {v}"))),
        (v, _) => sources.push(export_source(c, m, v.unwrap_or(&Value::Null))?),
    }
    let read = |key: &str| p.get(key).filter(|v| !v.is_null()).cloned();
    let options = crate::export::Options {
        page: match read("page") {
            Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`page`: {e}")))?,
            None => Default::default(),
        },
        quality: match num(c, p, "quality")? {
            Some(q) if (1.0..=100.0).contains(&q) => Some(q as u8),
            Some(q) => return Err(bad(c, format!("`quality` is 1 to 100, not {q}"))),
            None => None,
        },
        ifc_origin: ifc_origin(c, p)?,
        pdf: match read("pdf") {
            Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`pdf`: {e}")))?,
            None => Default::default(),
        },
        selected: match p.get("selected") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(ids)) if ids.len() <= 50_000 => {
                let mut out = Vec::new();
                for v in ids {
                    let g: Guid = serde_json::from_value(v.clone()).map_err(|_| bad(c, format!("`selected`: `{v}` isn't an element")))?;
                    let id = m.elements.id(g).ok_or_else(|| bad(c, format!("`selected`: there's no element {v}")))?;
                    out.push(m.guid(id));
                }
                out
            }
            Some(v) => return Err(bad(c, format!("`selected` is a list of at most 50000 elements, not {v}"))),
        },
    };
    let folders = match read("folders") {
        Some(v) => serde_json::from_value(v).map_err(|e| bad(c, format!("`folders`: {e}")))?,
        None => Default::default(),
    };
    let items: Vec<crate::export::Item> =
        sources.iter().map(|id| crate::export::Item { view: id.map(|id| m.guid(id)), format: format.clone() }).collect();
    // One file at `path`: its folder and its name as they are, a PDF's several sources its pages.
    let job = match (string(c, p, "path")?, string(c, p, "folder")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path` (one file) or `folder` (a file each), not both")),
        (Some(path), None) => {
            let path = PathBuf::from(path);
            let stem = path.file_stem().map(|s| s.to_string_lossy().replace('{', "{{").replace('}', "}}")).unwrap_or_default();
            if stem.is_empty() {
                return Err(bad(c, "`path` names no file"));
            }
            let folder = path.parent().filter(|f| !f.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), PathBuf::from);
            crate::export::Job {
                items,
                folder,
                name: Some(stem.clone()),
                combine: Some(stem),
                overwrite: true,
                options,
                ..Default::default()
            }
        }
        (None, Some(folder)) => crate::export::Job {
            items,
            folder: PathBuf::from(folder),
            name: string(c, p, "name")?,
            folders,
            combine: string(c, p, "combine")?,
            overwrite: flag(c, p, "overwrite")?,
            options,
            ..Default::default()
        },
        (None, None) => return Err(bad(c, "`path` (one file) or `folder` (a file each) is required")),
    };
    let model = output_images(s, job.items.iter().filter_map(|item| item.view));
    let report = crate::export::run(&model, &s.exports, &job, &crate::export::Ctx::quiet()).map_err(|e| bad(c, e))?;
    if report.written.is_empty() {
        let why: Vec<String> = report.failed.iter().map(|f| format!("{}: {}", f.of, f.error)).collect();
        return Err(bad(c, format!("nothing was written; {}", why.join("; "))));
    }
    Ok(json!(report))
}

pub(super) fn export_formats(s: &mut Session, _: &Value) -> R {
    let formats: Vec<Value> = s
        .exports
        .all()
        .iter()
        .map(|f| {
            json!({"id": f.id(), "label": f.label(), "extension": f.extension(), "family": f.family(), "status": f.status(),
                "takes": f.takes(), "combines": f.combines(), "paged": f.paged()})
        })
        .collect();
    let mut tokens: Vec<String> = crate::export::ModelTokens::NAMES.iter().map(|n| n.to_string()).collect();
    tokens.extend(crate::export::ModelTokens::information().iter().map(|n| n.to_string()));
    tokens.extend(crate::export::ModelTokens::parameters(&s.model));
    Ok(json!({"formats": formats, "tokens": tokens}))
}

pub(super) fn autosave(s: &mut Session, p: &Value) -> R {
    let path = PathBuf::from(string("autosave", p, "path")?.ok_or_else(|| bad("autosave", "`path` is required"))?);
    if s.path.as_ref() == Some(&path) {
        return Err(bad("autosave", "the recovery file must differ from the saved project"));
    }
    if ext(&path) != crate::files::BACKUP {
        return Err(bad("autosave", "use a .barch recovery file"));
    }
    // As large as the project is: `recover` opens it held to the memory that's free, as `open` does.
    let compressed = write_project(&s.model, "autosave", p, &path)?;
    Ok(json!({"path": path, "format": crate::files::PROJECT, "compressed": compressed}))
}

pub(super) fn recover(s: &mut Session, p: &Value) -> R {
    // Parse all params before open resets the session, so invalid input cannot partially recover.
    let project = string("recover", p, "project")?.map(PathBuf::from);
    let result = open_file(s, p)?;
    // Its links are read from where the project lives, not from where the backup does.
    s.path = project;
    Ok(with_links(s, result))
}

pub(super) fn write_plan(d: &render::Drawing, path: &Path) -> Result<(), String> {
    let bytes = match ext(path).as_str() {
        "svg" => render::svg(d).into_bytes(),
        "png" => render::png(d)?,
        other => return Err(format!("render: write a .png or .svg, not `.{other}`")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A picture that only comes as PNG (the 3D view, a section): written to `path`, a .png, when
/// there is one, else returned in base64; `info` says what it is.
pub(super) fn png_reply(c: &str, p: &Value, png: Vec<u8>, mut info: Value) -> R {
    match string(c, p, "path")? {
        Some(path) if ext(Path::new(&path)) == "png" => {
            std::fs::write(&path, png).map_err(|e| bad(c, format!("{path}: {e}")))?;
            info["path"] = json!(path);
        }
        Some(path) => return Err(bad(c, format!("only plans make SVGs; save this view as .png, not as {path}"))),
        None => info["pngBase64"] = json!(base64(&png)),
    }
    Ok(info)
}

pub(super) fn undo(s: &mut Session, p: &Value) -> R {
    let count = steps("undo", p)?;
    match s.author.clone() {
        Some(by) => s.undo_own(&by, false, count),
        None => s.step_back(false, count),
    }
}

pub(super) fn redo(s: &mut Session, p: &Value) -> R {
    let count = steps("redo", p)?;
    match s.author.clone() {
        Some(by) => s.undo_own(&by, true, count),
        None => s.step_back(true, count),
    }
}

/// How many steps undo or redo takes: `count`, 1 by default.
pub(super) fn steps(c: &str, p: &Value) -> Result<usize, String> {
    if let Some(key) = p.as_object().and_then(|o| o.keys().find(|k| k.as_str() != "count")) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    count_opt(c, p, "count", 1)
}

pub(super) fn highrise(s: &mut Session, p: &Value) -> R {
    let params = p.as_object().ok_or_else(|| bad("highrise", "params must be an object"))?;
    if let Some(key) = params.keys().find(|k| k.as_str() != "storeys") {
        return Err(bad("highrise", format!("unknown parameter `{key}`")));
    }
    let storeys = count_opt("highrise", p, "storeys", 20)?;
    if !(1..=80).contains(&storeys) {
        return Err(bad("highrise", "`storeys` must be between 1 and 80"));
    }
    let model = crate::sample::highrise(storeys as u32)?;
    let elements = model.elements.len();
    s.reset(model, None);
    Ok(json!({"storeys": storeys, "elements": elements}))
}

pub(super) fn tower(s: &mut Session, p: &Value) -> R {
    let c = "tower";
    let params = p.as_object().ok_or_else(|| bad(c, "params must be an object"))?;
    if let Some(key) = params.keys().find(|k| !["storeys", "plate", "annotation", "sheets"].contains(&k.as_str())) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let plate = match p.get("plate") {
        v if absent(v) => crate::sample::tower::Plate::REFERENCE,
        Some(Value::String(s)) if s == "reference" => crate::sample::tower::Plate::REFERENCE,
        Some(Value::String(s)) if s == "small" => crate::sample::tower::Plate::SMALL,
        _ => return Err(bad(c, "`plate` must be `reference` or `small`")),
    };
    let max = crate::sample::tower::MAX_STOREYS;
    let storeys = count_opt(c, p, "storeys", max as usize)?;
    let storeys = u32::try_from(storeys)
        .ok()
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| bad(c, format!("`storeys` must be between 1 and {max}")))?;
    let drawings = crate::sample::tower::Drawings { annotation: flag(c, p, "annotation")?, sheets: flag(c, p, "sheets")? };
    let model = crate::sample::tower::drawn(plate, storeys, drawings)?;
    let elements = model.elements.len();
    s.reset(model, None);
    Ok(json!({"storeys": storeys, "elements": elements}))
}

#[cfg(test)]
#[test]
fn archicad_project_extensions_open_unsaved_and_insert_without_writing_the_source() {
    let dir = tempfile::tempdir().unwrap();
    for (name, format) in [("House.PLN", "PLN"), ("Home.PlA", "PLA")] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"source").unwrap();
        let params = json!({"path": path});
        let mut s = Session::new();
        s.project_reader = Some(|_, _, _| {
            let mut source = Session::new();
            source.execute("wall", &json!({"points":[[0, 0], [4000, 0]]}))?;
            Ok(crate::engine::Imported {
                start: Some(source.model.guid(100001)),
                model: source.model,
                proxies: 0,
                skipped_drawings: 1,
                skipped_elements: 0,
                compatibility: json!({"drawing":"missing"}),
            })
        });
        let opened = s.execute("open", &params).unwrap();
        assert_eq!(opened["format"], format);
        assert_eq!(opened["elements"]["wall"], 1);
        assert_eq!(opened["start"], 100001);
        assert!(s.path.is_none() && s.dirty());
        assert!(s.execute("save", &params).unwrap_err().contains("read-only"));
        let mut into = Session::new();
        into.project_reader = s.project_reader;
        let inserted = into.execute("insert", &params).unwrap();
        assert_eq!(inserted["source"]["format"], format);
        assert_eq!(inserted["source"]["compatibility"], opened["compatibility"]);
        assert_eq!(into.model.elements.values().filter(|e| e.category() == "wall").count(), 1);
        into.execute("undo", &json!({})).unwrap();
        assert!(!into.model.elements.values().any(|e| e.category() == "wall"));
        assert_eq!(std::fs::read(path).unwrap(), b"source");
    }
}

#[cfg(test)]
mod max_file_tests {
    use super::*;

    #[test]
    fn an_ifc_file_may_be_twice_as_large_as_a_project_so_issue_264s_opens() {
        // Issue #264: an IFC file of 282,607,463 bytes was refused as too large; a project or an object keeps its 256 MiB.
        assert!(max_file("ifc") > 282_607_463);
        assert_eq!(max_file("ifc"), 512 << 20);
        for other in ["arch", "json", "", "ifczip", "IFC"] {
            assert_eq!(max_file(other), MAX_FILE, "{other}");
        }
    }
}
