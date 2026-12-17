//! Documented package.info trees and ZIP-wrapped trees. The linked LCF
//! remains a separate input, with no extraction into a project directory.
use super::*;
use serde_json::{Value, json};

const MAX_INFO: usize = 4 << 20;
fn relative(raw: &str) -> Result<String> {
    let s = raw.replace('\\', "/");
    if s.len() > MAX_PATH || s.contains([':', '\0']) || s.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return Err("invalid library package path".into());
    }
    Ok(s)
}

fn local(root: &Path, rel: &str) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for piece in relative(rel)?.split('/') {
        path.push(piece);
        let meta = path.symlink_metadata().map_err(|e| format!("{rel}: {e}"))?;
        if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
            return Err("library package path must be local".into());
        }
    }
    Ok(path)
}

fn xml(text: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 32768, ..Default::default() })
        .map_err(|e| format!("invalid package description at {}", e.pos()))
}

fn bounded(reader: impl Read, limit: usize, budget: &mut Budget) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit.min(budget.bytes) as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("package size limit".into());
    }
    budget.take(bytes.len())?;
    Ok(bytes)
}

pub(super) fn index(
    path: &Path,
    relative_path: &Path,
    folder: bool,
    index: &mut Catalog,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let mut zip = if folder {
        None
    } else {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let archive =
            zip::ZipArchive::new(BufReader::new(file)).map_err(|_| "unknown LIBPACK container, select a package.info folder or LCF")?;
        if archive.len() > 16384 {
            return Err("too many library package entries".into());
        }
        Some(archive)
    };
    let mut read = |name: &str, limit: usize, budget: &mut Budget| -> Result<Vec<u8>> {
        if cancelled() {
            return Err("cancelled".into());
        }
        if let Some(archive) = &mut zip {
            let file = archive.by_name(&relative(name)?).map_err(|_| format!("missing package file {name}"))?;
            if file.size() > limit.min(budget.bytes) as u64 {
                return Err("expanded package size limit".into());
            }
            bounded(file, limit, budget)
        } else {
            bounded(File::open(local(path, name)?).map_err(|e| e.to_string())?, limit, budget)
        }
    };
    let info = String::from_utf8(read("package.info", MAX_INFO, budget)?).map_err(|_| "package.info is not UTF-8")?;
    let doc = xml(&info)?;
    let root = doc.root_element();
    if !root.has_tag_name("Package") {
        return Err("missing Package node".into());
    }
    let id = root.attribute("packageID").filter(|s| !s.is_empty()).ok_or("missing package ID")?.to_lowercase();
    let version = |s: Option<&str>| s.and_then(|v| v.parse::<u32>().ok()).unwrap_or_default();
    let file = root.children().find(|n| n.has_tag_name("LCFPath")).and_then(|n| n.attribute("lcfPath")).ok_or("missing package LCF")?;
    let lcf = relative(file)?;
    if !lcf.to_ascii_lowercase().ends_with(".lcf") {
        return Err("expected LCF resource".into());
    }
    let mut dependencies = Vec::new();
    for node in root.descendants().filter(|n| n.has_tag_name("Dependency")) {
        let target = node.attribute("packageID").ok_or("missing dependency identifier")?.to_lowercase();
        dependencies.push(json!({"id":target,"min":version(node.attribute("minSubVersion"))}));
    }
    let mut tables = Vec::new();
    if let Some(location) =
        root.children().find(|n| n.has_tag_name("LocDataPath")).and_then(|n| n.text()).map(str::trim).filter(|s| !s.is_empty())
    {
        let info = String::from_utf8(read(location, MAX_INFO, budget)?).map_err(|_| "invalid localization XML")?;
        let loc = xml(&info)?;
        for node in loc.descendants().filter(|n| n.is_element()) {
            let kind = node.tag_name().name();
            let raw = match kind {
                "PathNameTable" | "MappingValueTable" | "Dictionary" => node.attribute("path"),
                "MappingDefinitions" => node.text(),
                _ => None,
            };
            let Some(name) = raw.map(str::trim).filter(|s| !s.is_empty()) else { continue };
            let name = relative(name)?;
            let data = read(&name, MAX_INFO, budget)?;
            if name.to_ascii_lowercase().ends_with(".json") {
                serde_json::from_slice::<serde::de::IgnoredAny>(&data).map_err(|e| format!("{name}: {e}"))?;
            }
            tables.push(json!({"path":name,"kind":kind,"language":node.attribute("language"),"size":data.len()}));
        }
    }
    let mut manifest = json!({"id":id,"name":root.attribute("displayName"),"version":version(root.attribute("version")),
        "subversion":version(root.attribute("subVersion")),"lcf":lcf,"dependencies":dependencies,"tables":tables});
    let prefix = if relative_path.as_os_str().is_empty() { Path::new(path.file_name().unwrap_or_default()) } else { relative_path };
    let label = prefix.to_string_lossy().replace('\\', "/");
    let first = index.entries.len();
    if folder {
        let local = local(path, &lcf)?;
        let file = File::open(&local).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        container::catalogue(&mut BufReader::new(file), len, &label, index, budget, cancelled)?;
        for item in &mut index.entries[first..] {
            budget.take(local.as_os_str().len())?;
            item.source = local.clone();
        }
    } else {
        let data: std::sync::Arc<[u8]> = read(&lcf, MAX_INPUT, budget)?.into();
        container::catalogue(&mut std::io::Cursor::new(data.as_ref()), data.len() as u64, &label, index, budget, cancelled)?;
        for item in &mut index.entries[first..] {
            item.embedded = Some(data.clone());
        }
    }
    manifest["entries"] = json!(index.entries.len() - first);
    if !tables.is_empty() {
        for item in &mut index.entries[first..] {
            if let Some(part) = &mut item.part {
                part.warnings.push("package localization mappings require review".into())
            }
        }
    }
    if index.packages.contains_key(&label) {
        return Err("duplicate package path".into());
    }
    index.packages.insert(label, manifest);
    Ok(())
}

pub(super) fn link(catalog: &mut Catalog) {
    let mut versions = BTreeMap::new();
    for pack in catalog.packages.values() {
        if let Some(id) = pack["id"].as_str() {
            versions
                .entry(id.to_owned())
                .and_modify(|v: &mut u64| *v = (*v).max(pack["subversion"].as_u64().unwrap_or_default()))
                .or_insert(pack["subversion"].as_u64().unwrap_or_default());
        }
    }
    for (name, pack) in &mut catalog.packages {
        let Some(deps) = pack.get_mut("dependencies").and_then(Value::as_array_mut) else { continue };
        let mut missing = Vec::new();
        for dep in deps {
            let id = dep["id"].as_str().unwrap_or_default().to_owned();
            let found = versions.get(&id).is_some_and(|&v| v >= dep["min"].as_u64().unwrap_or_default());
            dep["resolved"] = json!(found);
            if !found {
                missing.push(id);
            }
        }
        if !missing.is_empty() {
            for row in &mut catalog.entries {
                if row.path.starts_with(&format!("{name}/"))
                    && let Some(part) = &mut row.part
                {
                    part.warnings.push(format!("{} missing package dependencies", missing.len()));
                }
            }
        }
    }
}
