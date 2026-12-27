//! Translate a large library without retaining all its definitions in a preview.
//! A script can still look up a macro in any selected container.
use super::*;
use serde_json::{Value, json};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

/// Each worker owns a single position in a sliding window over the catalog.
/// The caller alone polls for cancellation and consumes rows. Do not start the
/// next translation on that worker until the visitor releases its current row:
/// even a slow first part cannot accumulate a backlog of ready definitions.
pub(super) fn ordered<T: Send>(
    count: usize,
    threads: usize,
    cancelled: &dyn Fn() -> bool,
    make: impl Fn(usize) -> T + Sync,
    mut consume: impl FnMut(usize, T) -> Result<()>,
) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    std::thread::scope(|scope| {
        // Dropping both ends held by the caller releases workers waiting either
        // to send a result or for the next index, before the scope joins them.
        let mut workers = Vec::new();
        for first in 0..threads.min(count) {
            let (send, ready) = sync_channel(0);
            let (resume, next) = sync_channel(1);
            let make = &make;
            if convert::worker()
                .spawn_scoped(scope, move || {
                    let mut i = first;
                    while send.send(make(i)).is_ok() {
                        let Ok(index) = next.recv() else { break };
                        i = index;
                    }
                })
                .is_err()
            {
                break;
            }
            workers.push((ready, resume));
        }
        let width = workers.len();
        if width == 0 {
            return Err("not enough memory to read the library".into());
        }
        for i in 0..count {
            let (ready, resume) = &workers[i % width];
            let row = loop {
                match ready.recv_timeout(Duration::from_millis(50)) {
                    Ok(row) => break row,
                    Err(RecvTimeoutError::Timeout) if cancelled() => return Err("cancelled".into()),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Err("library worker stopped".into()),
                }
            };
            if cancelled() {
                return Err("cancelled".into());
            }
            consume(i, row)?;
            if i + width < count {
                if cancelled() {
                    return Err("cancelled".into());
                }
                resume.send(i + width).map_err(|_| "library worker stopped")?;
            }
        }
        Ok(())
    })
}

pub(super) fn converted(entry: &Entry, result: Conversion) -> (&'static str, Value) {
    let part = entry.part.as_ref();
    let mut row = json!({"path":result.path,"status":result.status,"issues":result.issues,
        "guid":part.map(|p| &p.guid),"revision":part.map(|p| &p.revision),
        "features":result.features, "source_version":part.map(|p|p.version),
        "parameters":part.and_then(|p| p.parameters),"sizes_mm":part.map(|p| &p.sizes_mm),
        "dependencies":part.map_or(0,|p|p.dependencies.len())});
    if let Some(def) = result.definition {
        row["name"] = def["name"].clone();
        if let Some(source) = def.get("library_source") {
            row["library_source"] = source.clone();
        }
        row["definition"] = def;
    }
    (result.status, row)
}

/// An index has only the parameter header. Restore the same dimensions as a
/// full scan just for this part. Both loose and embedded GSM offsets were
/// range-checked and bounded by the binary reader before being retained.
#[cfg(feature = "archicad")]
fn dimensions(entry: &mut Entry) -> Result<()> {
    let Some(part) = entry.part.as_mut() else { return Ok(()) };
    let Some((at, len)) = part.params else { return Ok(()) };
    let bytes = if let Some(data) = entry.embedded.as_ref() {
        read_at(&mut std::io::Cursor::new(data.as_ref()), at, len)?
    } else {
        read_at(&mut File::open(&entry.source).map_err(|e| e.to_string())?, at, len)?
    };
    if bytes.get(..4) != Some(b"DRAP") {
        return Err("unavailable parameter table".into());
    }
    binary::parameters(&bytes, part)
}

/// Restore dimensions only on the worker, without changing the catalog used by macros.
fn package_row(catalog: &Catalog, entry: &Entry) -> Value {
    #[cfg(feature = "archicad")]
    let mut full;
    #[cfg(feature = "archicad")]
    let entry = if entry.part.as_ref().is_some_and(|p| p.placeable && p.params.is_some()) {
        full = entry.clone();
        if let Err(problem) = dimensions(&mut full) {
            full.part = None;
            full.error = Some(problem);
        }
        &full
    } else {
        entry
    };
    converted(entry, convert::on_worker(catalog, entry)).1
}

/// Visit each row once in catalog order, including dependencies and unsupported sources.
pub fn visit_sources(
    paths: &[PathBuf],
    settings: &Value,
    cancelled: &dyn Fn() -> bool,
    visit: &mut dyn FnMut(Value, &Value) -> Result<()>,
) -> Result<Value> {
    let mut catalog = stream_catalog(paths, settings, cancelled)?;
    let summary = json!(catalog.summary());
    let palettes = catalog.palettes.take().unwrap_or_default();
    visit_catalog(&catalog, &palettes, openarchistudio_oas::library_parallelism(), cancelled, visit)?;
    Ok(summary)
}

fn stream_catalog(paths: &[PathBuf], settings: &Value, cancelled: &dyn Fn() -> bool) -> Result<Catalog> {
    if paths.is_empty() || paths.len() > 256 {
        return Err("select 1 to 256 source files or folders".into());
    }
    let inputs = paths.iter().map(|p| p.as_path()).collect::<Vec<_>>();
    let start = Catalog { selection: Some(BTreeSet::new()), palettes: Some(BTreeMap::new()), ..Default::default() };
    let mut catalog = inspect_into(&inputs, cancelled, start)?;
    let mut options = settings.clone();
    catalog.selection = selected_guids(&mut options)?;
    catalog.configure(&options)?;
    Ok(catalog)
}

#[cfg(feature = "archicad")]
pub fn visit_pictured_sources(
    paths: &[PathBuf],
    settings: &Value,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(Value, &Value, BTreeMap<String, Vec<u8>>) -> Result<()>,
) -> Result<Value> {
    let mut catalog = stream_catalog(paths, settings, cancelled)?;
    let sources = Vec::from_iter(std::mem::take(&mut catalog.picture_sources));
    catalog.trace_pictures = !sources.is_empty();
    let summary = json!(catalog.summary());
    let palettes = catalog.palettes.take().unwrap_or_default();
    let mut cache = container::StreamPictures::default();
    visit_catalog(&catalog, &palettes, openarchistudio_oas::library_parallelism(), cancelled, &mut |row, palette| {
        let files = cache.for_part(&sources, &row["features"], cancelled)?;
        visit(row, palette, files)
    })?;
    Ok(summary)
}

fn visit_catalog(
    catalog: &Catalog,
    palettes: &BTreeMap<String, Value>,
    threads: usize,
    cancelled: &dyn Fn() -> bool,
    visit: &mut dyn FnMut(Value, &Value) -> Result<()>,
) -> Result<()> {
    // A loose object can refer to a material supplied by another source. If
    // two libraries disagree about it, only their own members know which one.
    let common = if !palettes.is_empty() && catalog.entries.iter().any(|e| !e.source.as_os_str().is_empty()) {
        let mut shared = BTreeMap::<&str, Option<&Value>>::new();
        for value in palettes.values().filter_map(Value::as_object) {
            for (name, entry) in value {
                let old = shared.entry(name).or_insert(Some(entry));
                if *old != Some(entry) {
                    *old = None;
                }
            }
        }
        Value::Object(shared.into_iter().filter_map(|(name, v)| Some((name.to_owned(), v?.clone()))).collect())
    } else {
        Value::Null
    };
    let selected = preview::selected_parts(catalog, cancelled)?;
    ordered(
        selected.len(),
        threads,
        cancelled,
        |i| package_row(catalog, selected[i]),
        |i, row| {
            let own = selected[i].path.rsplit_once('/').and_then(|(label, _)| palettes.get(label));
            visit(row, own.unwrap_or(&common))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn library_workers_bound_unconsumed_rows_and_preserve_the_first_error() {
        let started = AtomicUsize::new(0);
        let mut delivered = Vec::new();
        let result = ordered(
            1_000,
            3,
            &|| false,
            |i| {
                started.fetch_add(1, Ordering::SeqCst);
                format!("part {i}")
            },
            |i, row| {
                assert!(started.load(Ordering::SeqCst) <= delivered.len() + 3);
                assert_eq!(i, delivered.len());
                assert_eq!(row, format!("part {i}"));
                delivered.push(i);
                if i == 6 { Err("cannot write row 6".into()) } else { Ok(()) }
            },
        );
        assert_eq!(result.unwrap_err(), "cannot write row 6");
        assert_eq!(delivered, (0..=6).collect::<Vec<_>>());
        assert!(started.into_inner() <= 9);
    }

    #[test]
    fn library_workers_cancel_before_dispatch_and_between_callbacks() {
        let stop = Cell::new(true);
        let mut count = 0;
        for expected in [0, 1] {
            let result = ordered(
                300,
                3,
                &|| stop.get(),
                |i| i,
                |i, row| {
                    assert_eq!((i, row), (0, 0));
                    count += 1;
                    stop.set(true);
                    Ok(())
                },
            );
            assert_eq!(result.unwrap_err(), "cancelled");
            assert_eq!(count, expected);
            stop.set(false);
        }
    }

    #[cfg(feature = "archicad")]
    #[test]
    fn library_workers_stream_dimensions_and_palettes_in_catalog_order() {
        // A single length parameter in a version 27 table, at a nonzero offset in a container.
        let mut bytes = vec![0; 9 + 65 + 16 + 72];
        let table = &mut bytes[9..];
        table[..4].copy_from_slice(b"DRAP");
        table[6] = 27;
        table[65] = 1;
        let record = &mut table[65 + 16..];
        record[0] = 2;
        record[16..24].copy_from_slice(&1.25f64.to_le_bytes());
        record[24] = b'A';
        let part = Part { placeable: true, params: Some((9, table.len())), ..Default::default() };
        let valid = Entry { path: "A/unit.gsm".into(), embedded: Some(bytes.into()), part: Some(part.clone()), ..Default::default() };
        let invalid =
            Entry { path: "B/unit.gsm".into(), embedded: Some(vec![0; 9 + 65 + 16 + 72].into()), part: Some(part), ..Default::default() };
        let dependency = Entry { path: "macro.gsm".into(), source: "macro.gsm".into(), part: Some(Part::default()), ..Default::default() };
        let catalog = Catalog {
            entries: vec![valid, invalid, dependency],
            native: BTreeMap::from([("A/unit.gsm".into(), json!({"name":"Unit"}))]),
            ..Default::default()
        };
        let palettes = BTreeMap::from([("A".into(), json!({"clay":5,"glass":1})), ("B".into(), json!({"clay":6,"glass":1}))]);
        let stream = |threads| {
            let mut rows = Vec::new();
            visit_catalog(&catalog, &palettes, threads, &|| false, &mut |row, palette| {
                rows.push((row, palette.clone()));
                Ok(())
            })
            .unwrap();
            rows
        };
        let rows = stream(3);
        assert_eq!(rows, stream(1));
        assert_eq!(rows[0].0["sizes_mm"]["A"], 1250.);
        assert_eq!(rows[0].0["parameters"], 1);
        assert_eq!(rows[0].1, palettes["A"]);
        assert_eq!(rows[1].0["status"], "unsupported");
        assert_eq!(rows[1].0["issues"][0], "unavailable parameter table");
        assert_eq!(rows[1].1, palettes["B"]);
        assert_eq!(rows[2].0["status"], "dependency");
        assert_eq!(rows[2].1, json!({"glass":1}));
        assert!(catalog.entries[0].part.as_ref().unwrap().sizes_mm.is_empty());
    }
}
