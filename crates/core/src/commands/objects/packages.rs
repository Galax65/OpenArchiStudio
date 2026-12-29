//! Export an entire source library without inserting it in the current project.
//! The reader owns the macro index, the writer owns just the current package.
//! The JSONL inventory contains identities and outcomes, never source scripts.
use super::*;
use crate::{engine::ObjectStream, favorites::MaterialEntry, project_file};
use openarchistudio_oas as oas;
use std::fs::File;
use std::io::{BufWriter, Read, Write};

const COMMAND: &str = "library_package";
const REPORT: &str = "report.jsonl";
type Materials = BTreeMap<String, MaterialEntry>;

pub(super) struct Record {
    pub(super) source: Value,
    pub(super) item: Value,
    pub(super) materials: Materials,
}

/// Project export keeps the real part identities for lossless transfer and
/// a separate revision of the portable content for cross-project comparison.
pub(super) fn record(
    model: &Model,
    name: &str,
    object: &ObjectDefinition,
    include_materials: bool,
    identity: impl FnOnce() -> Result<String, String>,
) -> Result<Record, String> {
    let mut data = serde_json::to_value(object).map_err(|e| e.to_string())?;
    data["name"] = json!(name);
    if object.library_id.is_empty() {
        data["library_id"] = json!(identity()?);
    }
    let source = oas::encode(data)?;
    if !source["id"].as_str().is_some_and(|s| !s.is_empty() && s.len() <= 256 && !s.contains(['/', '\\'])) {
        return Err("invalid object ID".into());
    }
    let mut materials = Materials::new();
    if include_materials {
        for key in object.materials() {
            if !key.is_empty()
                && let Some(mat) = MaterialEntry::of(model, key)
            {
                materials.entry(key.to_string()).or_insert(mat);
            }
        }
    }
    let content = crate::files::object_source(name, &object.portable_object())?;
    let item = json!({"name":name,"id":source["id"],"revision":oas::revision(&source),
        "content_revision":oas::revision(&content),"source_status":oas::source_status(&source)?,
        "materials":materials.keys().collect::<Vec<_>>()});
    Ok(Record { source, item, materials })
}

pub(super) fn archive(manifest: &Value, objects: &[u8], materials: &Materials, max: usize) -> Result<Vec<u8>, String> {
    let manifest = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
    let assets = serde_json::to_vec(materials).map_err(|e| e.to_string())?;
    if manifest.len() + objects.len() + assets.len() > max.min(oas::MAX_PACKAGE) {
        return Err("library too large".into());
    }
    project_file::zip_files(&[("manifest.json", &manifest, true), ("objects.json", objects, true), ("materials.json", &assets, true)])
}

pub(in crate::commands) fn run(s: &mut Session, p: &Value) -> R {
    write(s.object_stream.ok_or("no library reader installed")?, p, &|| false, &mut |_| {})
}

fn limit(p: &Value, key: &str, max: usize) -> Result<usize, String> {
    let Some(value) = p.get(key) else { return Ok(max) };
    value
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&v| (1..=max).contains(&v))
        .ok_or_else(|| bad(COMMAND, format!("{key} must be between 1 and {max}")))
}

fn file(n: usize) -> String {
    format!("Library-{n:04}.{}", crate::files::PACKAGE)
}

struct Location {
    package: usize,
    bytes: std::ops::Range<usize>,
    revision: String,
}

struct Batch {
    objects: Vec<u8>,
    items: Vec<Value>,
    materials: Materials,
    added: usize,
    preview: usize,
    image_owner: BTreeMap<String, String>,
    fill_owner: BTreeMap<String, String>,
}

impl Batch {
    fn new() -> Self {
        Self {
            objects: vec![b'['],
            items: vec![],
            materials: Materials::new(),
            added: 0,
            preview: 0,
            image_owner: BTreeMap::new(),
            fill_owner: BTreeMap::new(),
        }
    }

    fn conflicts(&self, incoming: &Materials) -> bool {
        incoming.iter().any(|(key, entry)| {
            self.materials.get(key).is_some_and(|old| old != entry)
                || entry.images.iter().any(|(id, v)| self.image_owner.get(id).is_some_and(|name| self.materials[name].images[id] != *v))
                || entry
                    .fill_patterns
                    .iter()
                    .any(|(id, v)| self.fill_owner.get(id).is_some_and(|name| self.materials[name].fill_patterns[id] != *v))
        })
    }

    /// The empty archive already accounts for all brackets. Count the two
    /// separators between objects and only the material keys introduced here.
    fn cost(&self, bytes: &[u8], record: &Record) -> Result<usize, String> {
        let mut size = bytes.len() + record.item.to_string().len() + 2 * usize::from(!self.items.is_empty());
        let mut comma = !self.materials.is_empty();
        for (key, material) in &record.materials {
            if !self.materials.contains_key(key) {
                size += usize::from(comma) + json!(key).to_string().len() + 1;
                size += serde_json::to_vec(material).map_err(|e| e.to_string())?.len();
                comma = true;
            }
        }
        Ok(size)
    }

    fn add(&mut self, record: Record, bytes: &[u8], cost: usize) -> std::ops::Range<usize> {
        if !self.items.is_empty() {
            self.objects.push(b',');
        }
        let start = self.objects.len();
        self.objects.extend_from_slice(bytes);
        self.items.push(record.item);
        for (name, entry) in record.materials {
            if !self.materials.contains_key(&name) {
                self.image_owner.extend(entry.images.keys().map(|id| (id.clone(), name.clone())));
                self.fill_owner.extend(entry.fill_patterns.keys().map(|id| (id.clone(), name.clone())));
                self.materials.insert(name, entry);
            }
        }
        self.added += cost;
        start..self.objects.len()
    }
}

struct Writer<'a> {
    directory: &'a Path,
    stream: ObjectStream,
    manifest: Value,
    max_bytes: usize,
    remaining: usize,
    max_objects: usize,
    batch: Batch,
    saved: usize,
    ids: BTreeMap<String, Location>,
    names: BTreeMap<String, usize>,
    duplicates: usize,
    alternatives: usize,
    objects: usize,
}

impl Writer<'_> {
    fn flush(&mut self) -> Result<(), String> {
        if self.batch.items.is_empty() {
            return Ok(());
        }
        let mut batch = std::mem::replace(&mut self.batch, Batch::new());
        batch.objects.push(b']');
        self.manifest["objects"] = Value::Array(batch.items);
        let bytes = archive(&self.manifest, &batch.objects, &batch.materials, self.max_bytes)?;
        self.manifest["objects"] = json!([]);
        let path = self.directory.join(file(self.saved + 1));
        let mut out = File::create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.write_all(&bytes).and_then(|()| out.sync_all()).map_err(|e| format!("{}: {e}", path.display()))?;
        self.saved += 1;
        Ok(())
    }

    /// A matching name, GUID or revision alone is insufficient. Verify exact
    /// object bytes and every referenced material, including fills and images.
    fn same(&self, old: &Location, bytes: &[u8], materials: &Materials) -> Result<bool, String> {
        if old.bytes.len() != bytes.len() {
            return Ok(false);
        }
        let equal = |objects: &[u8], assets: &Materials| {
            objects.get(old.bytes.clone()) == Some(bytes) && materials.iter().all(|(k, v)| assets.get(k) == Some(v))
        };
        if old.package == self.saved + 1 {
            return Ok(equal(&self.batch.objects, &self.batch.materials));
        }
        let path = self.directory.join(file(old.package));
        let mut data = Vec::new();
        let limit = oas::MAX_PACKAGE + (1 << 20);
        File::open(path).and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut data)).map_err(|e| e.to_string())?;
        if data.len() > limit {
            return Err("object package too large".into());
        }
        let files = project_file::unzip_files(&data, oas::MAX_PACKAGE as u64)?;
        let get = |name| files.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_slice()).ok_or("missing package entry");
        let assets = serde_json::from_slice(get("materials.json")?).map_err(|e| e.to_string())?;
        Ok(equal(get("objects.json")?, &assets))
    }

    fn put(&mut self, record: Record, row: &mut Value) -> Result<(), String> {
        let id = record.item["id"].as_str().ok_or("missing object ID")?.to_owned();
        let name = record.item["name"].as_str().ok_or("missing object name")?.to_owned();
        let revision = row["revision"].as_str().unwrap_or("").to_owned();
        let bytes = serde_json::to_vec(&record.source).map_err(|e| e.to_string())?;
        row["id"] = json!(id);
        row["name"] = json!(name);
        row["content_revision"] = record.item["content_revision"].clone();
        if let Some(old) = self.ids.get(&id)
            && old.revision == revision
            && self.same(old, &bytes, &record.materials)?
        {
            row["package"] = json!(file(old.package));
            row["outcome"] = json!("duplicate");
            self.duplicates += 1;
            return Ok(());
        }
        let current = self.saved + 1;
        let conflict = self.ids.get(&id).map(|old| old.package).max(self.names.get(&name).copied());
        let resources = self.batch.conflicts(&record.materials);
        if let Some(previous) = conflict.or_else(|| resources.then_some(current)) {
            row["alternative_to"] = json!(file(previous));
            self.alternatives += 1;
        }
        if conflict == Some(current) || resources || self.batch.items.len() >= self.max_objects {
            self.flush()?;
        }
        let mut cost = self.batch.cost(&bytes, &record)?;
        if self.batch.added + cost > self.remaining {
            self.flush()?;
            cost = self.batch.cost(&bytes, &record)?;
        }
        let mut preview = (self.stream.preview_bytes)(&file(self.saved + 1), &record.source)?;
        if self.batch.preview + preview > oas::MAX_PACKAGE && !self.batch.items.is_empty() {
            self.flush()?;
            cost = self.batch.cost(&bytes, &record)?;
            preview = (self.stream.preview_bytes)(&file(self.saved + 1), &record.source)?;
        }
        if cost > self.remaining || preview > oas::MAX_PACKAGE {
            return Err(format!("object {name} with its materials does not fit in one package"));
        }
        self.batch.preview += preview;
        let range = self.batch.add(record, &bytes, cost);
        let package = self.saved + 1;
        self.ids.insert(id, Location { package, bytes: range, revision });
        self.names.insert(name, package);
        row["package"] = json!(file(package));
        row["outcome"] = json!("saved");
        self.objects += 1;
        Ok(())
    }
}

/// Strict loading runs in isolation. Keep the original object's identities
/// for export, never the temporary project's newly assigned part IDs.
fn validate(s: &mut Session, row: &mut Value, materials: &Value) -> Result<Record, String> {
    // A package must load into a fresh project alongside its built-ins.
    // Only disambiguate the display name. Keep the source name, ID and revision.
    let definition = &row["definition"];
    if let Some(name) = definition["name"].as_str().map(str::trim)
        && let Some(local) = s.model.objects.get(name)
        && definition["library_id"].as_str() != Some(local.library_id.as_str())
    {
        let mut number = 2;
        let mut candidate = format!("{name} ({number})");
        while s.model.objects.contains_key(&candidate) {
            number += 1;
            candidate = format!("{name} ({number})");
        }
        row["definition"]["name"] = json!(candidate);
    }
    let object = crate::files::check_library_entry(&s.model, row, materials)?;
    let definition = &row["definition"];
    let Loaded::New(name) = load_one(s, definition, materials, true, &mut BTreeSet::new())? else {
        return Err("object already present in an empty project".into());
    };
    s.model_mut().sync_library();
    s.model.check()?;
    let item = record(&s.model, &name, &object, true, || Ok(format!("object.{}", oas::revision(definition))))?;
    if object.materials().into_iter().any(|k| !k.is_empty() && !item.materials.contains_key(k)) {
        return Err("missing material in portable object".into());
    }
    Ok(item)
}

/// Shared by the command and the editor's cancellable background job. Never
/// write into a source tree. No package is committed if a pass is interrupted.
pub fn write(
    stream: ObjectStream,
    params: &Value,
    cancelled: &dyn Fn() -> bool,
    completed: &mut dyn FnMut(usize),
) -> Result<Value, String> {
    only(
        COMMAND,
        params,
        &["paths", "directory", "settings", "allow_partial", "allow_static", "max_objects", "max_bytes", "origin", "license"],
    )?;
    let paths: Vec<PathBuf> = serde_json::from_value(params["paths"].clone()).map_err(|_| "expected library source paths")?;
    if paths.is_empty() || paths.len() > 256 || paths.iter().any(|p| crate::files::is_archicad_project(p)) {
        return Err("choose 1 to 256 library files or folders without a PLN/PLA filter".into());
    }
    let partial = flag(COMMAND, params, "allow_partial")?;
    let snapshots = flag(COMMAND, params, "allow_static")?;
    let max_objects = limit(params, "max_objects", oas::MAX_OBJECTS)?;
    let max_bytes = limit(params, "max_bytes", oas::MAX_PACKAGE)?;
    let manifest = json!({"oaslib":oas::PACKAGE_VERSION,"objects":[],"origin":string(COMMAND,params,"origin")?,
        "license":string(COMMAND,params,"license")?});
    let remaining = max_bytes.checked_sub(manifest.to_string().len() + 4).ok_or("package limit is too small")?;
    let parent = PathBuf::from(string(COMMAND, params, "directory")?.ok_or("choose a destination folder")?);
    let absolute = parent.canonicalize().map_err(|e| format!("{}: {e}", parent.display()))?;
    for source in paths.iter().filter(|p| p.is_dir()) {
        if absolute.starts_with(source.canonicalize().map_err(|e| e.to_string())?) {
            return Err("choose a destination outside the source folders".into());
        }
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    let stage = tempfile::Builder::new().prefix("OAS-Library-").tempdir_in(&parent).map_err(|e| e.to_string())?;
    let mut report = BufWriter::new(File::create_new(stage.path().join(REPORT)).map_err(|e| e.to_string())?);
    let mut writer = Writer {
        directory: stage.path(),
        stream,
        max_objects,
        max_bytes,
        remaining,
        manifest,
        batch: Batch::new(),
        saved: 0,
        ids: BTreeMap::new(),
        names: BTreeMap::new(),
        duplicates: 0,
        alternatives: 0,
        objects: 0,
    };
    let mut scratch = Session::new();
    let empty = Arc::clone(&scratch.model);
    let mut totals = BTreeMap::<String, usize>::new();
    let (mut skipped, mut visited) = (0, 0);
    let summary = (stream.visit)(&paths, &params["settings"], cancelled, &mut |mut entry, materials| {
        if cancelled() {
            return Err("cancelled".into());
        }
        let mut row = json!({"path":entry["path"],"guid":entry["guid"],"revision":entry["revision"],"name":entry["name"],
            "dependencies":entry["dependencies"]});
        if row["name"].is_null()
            && let Some(stem) =
                entry["path"].as_str().and_then(|path| PathBuf::from(path).file_stem().map(|name| name.to_string_lossy().into_owned()))
        {
            row["name"] = json!(stem);
        }
        let mut record = None;
        if entry.get("definition").is_some() {
            scratch.model = Arc::clone(&empty);
            match validate(&mut scratch, &mut entry, materials) {
                Ok(item) => record = Some(item),
                Err(message) => {
                    entry["status"] = json!("unsupported");
                    row["error"] = json!(message);
                }
            }
        }
        let status = entry["status"].as_str().ok_or("missing source status")?;
        if let Some(source) = entry.get("library_source") {
            row["library_source"] = source.clone();
        }
        row["status"] = json!(status);
        row["issue_count"] = json!(entry["issues"].as_array().map_or(0, Vec::len));
        *totals.entry(status.to_owned()).or_default() += 1;
        if status == "converted" || (partial && status == "partial") || (snapshots && status == "static") {
            writer.put(record.ok_or("missing object definition")?, &mut row)?;
        } else if status == "dependency" {
            row["outcome"] = json!("dependency");
        } else {
            skipped += 1;
            row["outcome"] = json!("skipped");
            row["reason"] = json!(match status {
                "partial" => "requires allow_partial",
                "static" => "requires allow_static",
                _ if row.get("error").is_some() => "invalid object definition",
                _ if entry["issues"].as_array().is_some_and(|notes| notes.iter().any(|note| note == "no supported geometry")) => {
                    "no supported geometry"
                }
                _ => "unsupported source",
            });
        }
        writeln!(report, "{row}").map_err(|e| e.to_string())?;
        visited += 1;
        completed(visited);
        Ok(())
    })?;
    if cancelled() {
        return Err("cancelled".into());
    }
    writer.flush()?;
    report.flush().and_then(|()| report.get_ref().sync_all()).map_err(|e| e.to_string())?;
    drop(report);
    if cancelled() {
        return Err("cancelled".into());
    }
    let result = json!({"directory":stage.path(),"report":stage.path().join(REPORT),"packages":writer.saved,
        "objects":writer.objects,"duplicates":writer.duplicates,"alternatives":writer.alternatives,"skipped":skipped,
        "visited":visited,"totals":totals,"summary":summary});
    drop(writer);
    let _ = stage.keep();
    Ok(result)
}
