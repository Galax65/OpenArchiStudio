//! A library has three bounded JSON entries. Never materialise an archive path on disk.
use super::*;
use openarchistudio_oas as oas;
use serde_json::Value;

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
    let version = manifest["oaslib"].as_u64().filter(|v| (1..=oas::VERSION).contains(v));
    if version.is_none() {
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
        let key = format!("{label}/{id}.oas");
        budget.take(key.len() * 2)?;
        if catalog.native.contains_key(&key) {
            return Err(format!("duplicate package path {key}"));
        }
        let part = Part {
            version: source["oas"].as_u64().unwrap_or_default() as u16,
            signature: "OAS".into(),
            placeable: true,
            guid: id.into(),
            revision,
            ..Default::default()
        };
        let entry = Entry {
            path: key,
            source: PathBuf::new(),
            #[cfg(feature = "archicad")]
            embedded: None,
            offset: 0,
            length: 0,
            part: Some(part),
            error: None,
        };
        entries.push((entry, oas::decode(source)?));
    }
    if catalog.packages.contains_key(label) {
        return Err("duplicate package path".into());
    }
    catalog.resources += materials.len();
    catalog.materials.extend(materials);
    for (entry, definition) in entries {
        catalog.native.insert(entry.path.clone(), definition);
        catalog.entries.push(entry);
    }
    catalog.packages.insert(label.to_owned(), manifest);
    Ok(())
}
