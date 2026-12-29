//! Independent library parts share a read-only macro index. The calling thread
//! owns cancellation, the preview budget and the order in which the user sees results.
use super::{Catalog, Entry, Result, convert};
use serde_json::Value;
use std::collections::BTreeMap;

fn row(catalog: &Catalog, entry: &Entry) -> (&'static str, Value, usize) {
    let (status, row) = super::visit::converted(entry, convert::on_worker(catalog, entry));
    let size = row.to_string().len();
    (status, row, size)
}

pub(super) fn selected_parts<'a>(catalog: &'a Catalog<'a>, cancelled: &dyn Fn() -> bool) -> Result<Vec<&'a Entry<'a>>> {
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
    Ok(selected)
}

pub(super) fn parts(catalog: &Catalog, cancelled: &dyn Fn() -> bool, totals: &mut BTreeMap<&'static str, usize>) -> Result<Vec<Value>> {
    let selected = selected_parts(catalog, cancelled)?;
    collect(catalog, &selected, cancelled, totals, openarchistudio_oas::library_parallelism(), openarchistudio_oas::MAX_PACKAGE)
}

fn collect(
    catalog: &Catalog,
    selected: &[&Entry],
    cancelled: &dyn Fn() -> bool,
    totals: &mut BTreeMap<&'static str, usize>,
    threads: usize,
    mut remaining: usize,
) -> Result<Vec<Value>> {
    let mut rows = vec![Value::Null; selected.len()];
    super::visit::dispatch(
        selected.len(),
        threads,
        super::visit::Delivery::Ready,
        cancelled,
        |i| row(catalog, selected[i]),
        |i, (status, row, size)| {
            remaining = remaining.checked_sub(size).ok_or("preview too large, select fewer sources")?;
            *totals.entry(status).or_default() += 1;
            rows[i] = row;
            Ok(())
        },
    )?;
    Ok(rows)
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
