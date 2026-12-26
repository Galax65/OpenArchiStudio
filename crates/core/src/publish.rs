//! What `publish` has beside its part in `openarchistudio-model`.

use crate::export;
use crate::export::Ctx;
use crate::export::Format;
use crate::export::Item;
use crate::export::Job;
use crate::export::Registry;
use crate::export::Report;
use crate::model::Model;
pub use openarchistudio_exchange::publish::*;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/// The views of print set `name` that `format` can write, as a job's items.
pub fn items(m: &Model, name: &str, format: &dyn Format) -> Vec<Item> {
    let Some(set) = m.print_sets.get(name) else { return Vec::new() };
    set.views
        .iter()
        .filter(|g| {
            let kind = m.elements.id(**g).and_then(|id| export::kind_of(m, Some(id)));
            kind.is_some_and(|k| format.takes().iter().any(|t| k.gives().contains(t)))
        })
        .map(|g| Item { view: Some(*g), format: format.id().to_string() })
        .collect()
}

/// One entry of a set made ready: what it is of, and its job, or why it has none.
pub struct Planned {
    /// The folder's name and the print set's.
    pub folder: String,
    pub print_set: String,
    pub format: String,
    pub job: Result<Job, String>,
}

/// The jobs publishing set `name` is, one for each of its entries, in order, written under `root`.
pub fn plan(m: &Model, registry: &Registry, name: &str, root: &Path) -> Result<Vec<Planned>, String> {
    let set = m.publish_sets.get(name).ok_or_else(|| format!("there's no publishing set `{name}`"))?;
    let mut out = Vec::new();
    for f in &set.folders {
        let folder = root.join(f.path()?);
        for e in &f.entries {
            let job = registry.find(&e.format).map(Arc::clone).and_then(|format| {
                let items = items(m, &e.print_set, format.as_ref());
                if items.is_empty() {
                    return Err(format!("print set `{}` holds nothing {} writes", e.print_set, format.label()));
                }
                // One file of them all only where the format holds several.
                let combine = e.combine.clone().filter(|_| format.combines());
                Ok(Job {
                    items,
                    folder: folder.clone(),
                    name: e.name.clone(),
                    folders: export::Folders::Flat,
                    combine,
                    overwrite: set.overwrite,
                    options: e.options.clone(),
                    tokens: [("PrintSet".to_string(), e.print_set.clone()), ("PublishSet".to_string(), name.to_string())].into(),
                })
            });
            out.push(Planned { folder: f.name.clone(), print_set: e.print_set.clone(), format: e.format.clone(), job });
        }
    }
    Ok(out)
}

/// Publishes set `name` under `root`: each entry's files, in order. An entry that can't be written is reported and the rest
/// go on; it fails only when it can't start (no such set, nothing in it).
pub fn run(model: &Arc<Model>, registry: &Registry, name: &str, root: &Path, ctx: &Ctx) -> Result<Report, String> {
    let planned = plan(model, registry, name, root)?;
    if planned.is_empty() {
        return Err(format!("publishing set `{name}` holds no print sets: there is nothing to publish"));
    }
    let total: usize = planned.iter().map(|p| p.job.as_ref().map_or(1, |j| j.items.len())).sum();
    let mut report = Report::default();
    let mut done = 0;
    for p in planned {
        if (ctx.cancelled)() {
            report.cancelled = true;
            break;
        }
        let failed = |error: String| export::Failed { of: p.print_set.clone(), format: p.format.clone(), error };
        let job = match p.job {
            Ok(job) => job,
            Err(error) => {
                report.failed.push(failed(error));
                done += 1;
                continue;
            }
        };
        let steps = job.items.len();
        // The job counts its own steps: here they are steps of the whole set.
        let progress = |at: usize, _: usize, what: &str| (ctx.progress)(done + at.min(steps), total, what);
        let inner = Ctx { cancelled: ctx.cancelled, progress: &progress };
        let started_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let start = Instant::now();
        match export::run(model, registry, &job, &inner) {
            Ok(r) => {
                if !r.cancelled && r.failed.is_empty() {
                    let ended_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(started_ms, |d| d.as_millis() as u64);
                    report.published.push(TimedEntry {
                        folder: p.folder.clone(),
                        print_set: p.print_set.clone(),
                        format: p.format.clone(),
                        time: ExportTime { started_ms, ended_ms, duration_ms: start.elapsed().as_millis() as u64 },
                    });
                }
                report.written.extend(r.written);
                report.failed.extend(r.failed);
                report.cancelled |= r.cancelled;
            }
            Err(error) => report.failed.push(failed(error)),
        }
        done += steps;
        if report.cancelled {
            break;
        }
    }
    (ctx.progress)(done, total, "");
    Ok(report)
}
