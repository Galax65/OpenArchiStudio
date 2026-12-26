//! Independent library parts share a read-only macro index. The calling thread
//! owns cancellation, the preview budget and the order in which the user sees results.
use super::{Catalog, Entry, Result, convert};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

fn row(catalog: &Catalog, entry: &Entry) -> (&'static str, Value, usize) {
    let result = convert::on_worker(catalog, entry);
    let part = entry.part.as_ref();
    let mut row = json!({"path":result.path,"status":result.status,"issues":result.issues,
        "guid":part.map(|p| &p.guid),"revision":part.map(|p| &p.revision),
        "features":result.features, "source_version":part.map(|p|p.version),
        "parameters":part.and_then(|p| p.parameters),"sizes_mm":part.map(|p| &p.sizes_mm),
        "dependencies":part.map_or(0,|p|p.dependencies.len())});
    if let Some(def) = result.definition {
        row["name"] = def["name"].clone();
        row["definition"] = def;
    }
    let size = row.to_string().len();
    (result.status, row, size)
}

pub(super) fn parts(catalog: &Catalog, cancelled: &dyn Fn() -> bool, totals: &mut BTreeMap<&'static str, usize>) -> Result<Vec<Value>> {
    let mut selected = Vec::new();
    for entry in &catalog.entries {
        if cancelled() {
            return Err("cancelled".into());
        }
        if let Some(ids) = &catalog.selection
            && !entry.part.as_ref().is_some_and(|p| p.placeable && ids.contains(&p.guid.to_ascii_lowercase()))
        {
            continue;
        }
        selected.push(entry);
    }
    collect(catalog, &selected, cancelled, totals, openarchistudio_oas::library_parallelism(), 64 << 20)
}

fn collect(
    catalog: &Catalog,
    selected: &[&Entry],
    cancelled: &dyn Fn() -> bool,
    totals: &mut BTreeMap<&'static str, usize>,
    threads: usize,
    mut remaining: usize,
) -> Result<Vec<Value>> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        // With no queue, at most one unchecked definition per worker is live.
        // On cancel or failure the receiver drops before the scope joins the workers.
        let (send, receive) = sync_channel(0);
        for _ in 0..threads.min(selected.len()) {
            let (send, next) = (send.clone(), &next);
            if convert::worker()
                .spawn_scoped(scope, move || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(entry) = selected.get(i) else { break };
                        if send.send((i, row(catalog, entry))).is_err() {
                            break;
                        }
                    }
                })
                .is_err()
            {
                break;
            }
        }
        drop(send);
        let mut rows = vec![Value::Null; selected.len()];
        let mut done = 0;
        while done < selected.len() {
            if cancelled() {
                return Err("cancelled".into());
            }
            match receive.recv_timeout(Duration::from_millis(50)) {
                Ok((i, (status, row, size))) => {
                    remaining = remaining.checked_sub(size).ok_or("preview too large, select fewer sources")?;
                    *totals.entry(status).or_default() += 1;
                    rows[i] = row;
                    done += 1;
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err("not enough memory to read the library".into()),
            }
        }
        Ok(rows)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn library_workers_preserve_order_errors_and_the_shared_preview_limit() {
        let catalog = Catalog {
            entries: (0..22)
                .map(|i| Entry { path: format!("part {i}"), error: Some(format!("missing {i}")), ..Entry::default() })
                .collect(),
            ..Catalog::default()
        };
        let selected = catalog.entries.iter().collect::<Vec<_>>();
        let mut totals = BTreeMap::new();
        let alone = collect(&catalog, &selected, &|| false, &mut totals, 1, 1 << 20).unwrap();
        assert_eq!(totals["unsupported"], selected.len());
        let bytes = alone.iter().map(|r| r.to_string().len()).sum();
        let mut parallel = BTreeMap::new();
        let together = collect(&catalog, &selected, &|| false, &mut parallel, 4, bytes).unwrap();
        assert_eq!(totals, parallel);
        assert_eq!(together, alone);
        for (i, row) in alone.iter().enumerate() {
            assert_eq!(row["path"], format!("part {i}"));
            assert_eq!(row["issues"][0], format!("missing {i}"));
        }
        let err = collect(&catalog, &selected, &|| false, &mut parallel, 4, bytes - 1).unwrap_err();
        assert!(err.contains("preview too large"));
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            polls.get() > 2
        };
        assert_eq!(collect(&catalog, &selected, &cancel, &mut parallel, 4, bytes).unwrap_err(), "cancelled");
    }
}
