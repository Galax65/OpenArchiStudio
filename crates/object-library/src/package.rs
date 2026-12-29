//! A library has three bounded JSON entries. Never materialise an archive path on disk.
use super::*;
use openarchistudio_oas as oas;
use serde_json::Value;

fn member(key: String, id: &str, revision: String, source: &Value) -> Entry<'static> {
    let part = Part {
        version: source["oas"].as_u64().unwrap_or_default() as u16,
        signature: "OAS".into(),
        placeable: true,
        guid: id.into(),
        revision,
        ..Default::default()
    };
    Entry { path: key, part: Some(part), ..Default::default() }
}

/// Bytes a reader will charge for this member of a standalone package.
/// A short definition can have a relatively long inventory row.
pub fn package_preview_bytes(label: &str, source: &Value) -> Result<usize> {
    let id = source["id"].as_str().ok_or("missing object ID")?;
    let key = format!("{label}/{id}.oas");
    let entry = member(key.clone(), id, oas::revision(source), source);
    let mut catalog = Catalog::default();
    catalog.native.insert(key, oas::decode(source.clone())?);
    let (status, row) = visit::converted(&entry, convert::on_worker(&catalog, &entry));
    let origin = oas::source_status(source)?;
    let expected = if origin == "native" { "converted" } else { origin };
    if status != expected {
        return Err("cannot read generated native object".into());
    }
    Ok(row.to_string().len())
}

pub(super) fn index(path: &Path, label: &str, catalog: &mut Catalog, budget: &mut Budget, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let source = File::open(path).map_err(|e| e.to_string())?;
    if source.metadata().map_err(|e| e.to_string())?.len() > (oas::MAX_PACKAGE + (1 << 20)) as u64 {
        return Err("object package too large".into());
    }
    let mut archive = zip::ZipArchive::new(BufReader::new(source)).map_err(|e| e.to_string())?;
    if archive.len() != 3 {
        return Err("expected manifest, definitions and materials".into());
    }
    let mut left = oas::MAX_PACKAGE;
    let mut read = |key: &str| -> Result<Vec<u8>> {
        if cancelled() {
            return Err("cancelled".into());
        }
        let mut entry = archive.by_name(key).map_err(|e| format!("{key}: {e}"))?;
        let n = usize::try_from(entry.size()).map_err(|_| "entry too large")?;
        left = left.checked_sub(n).ok_or("expanded package too large")?;
        budget.take(n)?;
        let mut bytes = Vec::new();
        (&mut entry).take(n as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("{key}: {e}"))?;
        if bytes.len() != n {
            return Err(format!("invalid size of {key}"));
        }
        Ok(bytes)
    };
    let manifest: Value = serde_json::from_slice(&read("manifest.json")?).map_err(|e| e.to_string())?;
    if manifest["oaslib"].as_u64() != Some(oas::PACKAGE_VERSION) {
        return Err("unsupported OAS library version".into());
    }
    let list =
        manifest["objects"].as_array().filter(|v| !v.is_empty() && v.len() <= oas::MAX_OBJECTS).ok_or("invalid package catalogue")?;
    let objects: Vec<Value> = serde_json::from_slice(&read("objects.json")?).map_err(|e| e.to_string())?;
    if list.len() != objects.len() || catalog.entries.len() + objects.len() > MAX_ITEMS {
        return Err("invalid package object count".into());
    }
    let materials: BTreeMap<String, Value> = serde_json::from_slice(&read("materials.json")?).map_err(|e| e.to_string())?;
    for (name, m) in &materials {
        if catalog.materials.get(name).is_some_and(|v| v != m) {
            return Err(format!("packages disagree about material {name}"));
        }
    }
    let mut ids = BTreeSet::new();
    let mut entries = Vec::new();
    for (item, source) in list.iter().zip(objects) {
        if cancelled() {
            return Err("cancelled".into());
        }
        let id = item["id"].as_str().filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains(['/', '\\'])).ok_or("invalid object id")?;
        let revision = oas::revision(&source);
        if !ids.insert(id) || source["id"] != id || item["name"] != source["name"] || item["revision"] != revision {
            return Err(format!("inconsistent manifest entry {id}"));
        }
        if item["source_status"] != oas::source_status(&source)? {
            return Err(format!("inconsistent source status for {id}"));
        }
        let key = format!("{label}/{id}.oas");
        budget.take(key.len() * 2)?;
        if catalog.native.contains_key(&key) {
            return Err(format!("duplicate package path {key}"));
        }
        let entry = member(key, id, revision, &source);
        entries.push((entry, oas::decode(source)?));
    }
    if catalog.packages.contains_key(label) {
        return Err("duplicate package path".into());
    }
    catalog.resources += materials.len();
    if let Some(palettes) = &mut catalog.palettes {
        palettes.insert(label.to_owned(), Value::Object(materials.into_iter().collect()));
    } else {
        catalog.materials.extend(materials);
    }
    for (entry, definition) in entries {
        catalog.native.insert(entry.path.clone(), definition);
        catalog.entries.push(entry);
    }
    catalog.packages.insert(label.to_owned(), manifest);
    Ok(())
}
