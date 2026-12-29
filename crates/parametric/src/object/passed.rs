//! Object definitions checked once. A definition's check builds every variant's geometry, most of what a whole check of a small
//! project takes, and a command seldom touches a definition: what stands in the same allocation as when it passed, or is equal
//! to what did, isn't built again. What passed is known by [`Identity`], which holds no definition.

use super::ObjectDefinition;
use crate::shared::Identity;
use crate::shared::Shared;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::PoisonError;

pub type Objects = BTreeMap<String, ObjectDefinition>;

struct Passed {
    objects: Identity<Objects>,
    /// Every material the definitions asked for, and whether the project had it: the check's one question outside them.
    materials: BTreeMap<String, bool>,
}

/// How many projects' definitions are remembered: the open project's as its last edits left them, and what tests hold.
const KEPT: usize = 64;

static PASSED: Mutex<VecDeque<Passed>> = Mutex::new(VecDeque::new());

#[cfg(any(test, feature = "oracles"))]
thread_local! { pub static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The materials `objects` asked for when they passed, where the project answers the same now.
pub fn passed(objects: &Shared<Objects>, has_material: &dyn Fn(&str) -> bool) -> Option<BTreeMap<String, bool>> {
    let kept = PASSED.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |p: &&Passed| p.objects.is_of(objects) && p.materials.iter().all(|(m, had)| has_material(m) == *had);
    kept.iter().rev().find(same).map(|p| p.materials.clone())
}

type Materials = BTreeMap<String, bool>;

/// Account for each variant's evaluation and geometry. Cap the contribution
/// of one definition: one large object alone cannot keep other workers busy.
fn heavy(objects: &Objects) -> bool {
    let mut left = 8192_usize;
    for f in objects.values() {
        let work = f.parameters.len() + f.locals.len() + f.forms.len() + f.symbols.len();
        left = left.saturating_sub(work.saturating_mul(f.types.len()).min(2048));
        if left == 0 {
            return true;
        }
    }
    false
}

fn build(name: &str, definition: &ObjectDefinition, has_material: &dyn Fn(&str) -> bool, asked: &RefCell<Materials>) -> Result<(), String> {
    let ask = |m: &str| {
        let has = has_material(m);
        asked.borrow_mut().insert(m.to_owned(), has);
        has
    };
    definition.check_in(&ask, &mut vec![name.to_owned()], &mut 0).map_err(|e| format!("object `{name}`: {e}"))?;
    Ok(())
}

fn parallel(objects: &Objects, has_material: &(dyn Fn(&str) -> bool + Sync), workers: usize) -> Result<Materials, String> {
    // Take work in name order. On failure every earlier definition has
    // already started; finish those checks to preserve the first diagnostic.
    let queue = Mutex::new(Some(objects.iter().enumerate()));
    let take = || queue.lock().unwrap_or_else(PoisonError::into_inner).as_mut()?.next();
    let worker = || {
        let asked = RefCell::new(Materials::new());
        while let Some((index, (name, definition))) = take() {
            if let Err(why) = build(name, definition, has_material, &asked) {
                *queue.lock().unwrap_or_else(PoisonError::into_inner) = None;
                return Err((index, why));
            }
        }
        Ok(asked.into_inner())
    };
    let answer = std::thread::scope(|scope| {
        let mut running = Vec::new();
        // The caller participates even if no spare thread can be started.
        for _ in 1..workers {
            let Ok(handle) = std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(scope, worker) else { break };
            running.push(handle);
        }
        let mut total = worker();
        for handle in running {
            let part = handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            total = match (total, part) {
                (Ok(mut left), Ok(right)) => {
                    left.extend(right);
                    Ok(left)
                }
                (Err(a), Err(b)) => Err(a.min(b)),
                (Err(why), _) | (_, Err(why)) => Err(why),
            };
        }
        total
    });
    // The oracle belongs to the calling thread. Count through the first
    // error only, just as in the serial pass, not speculative work beyond it.
    #[cfg(any(test, feature = "oracles"))]
    BUILT.with(|n| n.set(n.get() + answer.as_ref().map_or_else(|(i, _)| i + 1, |_| objects.len())));
    answer.map_err(|(_, why)| why)
}

/// [`ObjectDefinition::check_in`] of every definition except those already
/// known to pass, reporting failures in order of name.
pub fn check(
    objects: &Shared<Objects>,
    before: Option<&Shared<Objects>>,
    has_material: &(dyn Fn(&str) -> bool + Sync),
) -> Result<(), String> {
    if passed(objects, has_material).is_some() {
        return Ok(());
    }
    let before = before.and_then(|b| Some((b, passed(b, has_material)?)));
    let workers = if before.is_none() && heavy(objects) { openarchistudio_oas::library_parallelism().min(objects.len()) } else { 1 };
    let materials = if workers > 1 {
        parallel(objects, has_material, workers)?
    } else {
        let (before, asked) = before.map_or_else(|| (None, Materials::new()), |(old, asked)| (Some(old), asked));
        let asked = RefCell::new(asked);
        for (name, definition) in objects {
            if before.is_some_and(|b| b.get(name) == Some(definition)) {
                continue;
            }
            #[cfg(any(test, feature = "oracles"))]
            BUILT.with(|n| n.set(n.get() + 1));
            build(name, definition, has_material, &asked)?;
        }
        asked.into_inner()
    };
    remember(objects, materials);
    Ok(())
}

/// Reuse the material queries of a successful check of these exact definitions.
/// The caller restoring from disk must have authenticated the project and build.
/// The normal lookup still verifies all external material references.
pub fn remember(objects: &Shared<Objects>, materials: BTreeMap<String, bool>) {
    let mut kept = PASSED.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= KEPT {
        kept.pop_front();
    }
    kept.push_back(Passed { objects: objects.identity(), materials });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn samples() -> Objects {
        ["Ash", "Birch", "Cedar", "Oak"]
            .into_iter()
            .map(|wood| {
                let object = serde_json::from_value(json!({
                    "types":{"Round":{}},
                    "forms":[{"sketch":[{"centre":[0,0],"radius":10}],"from":0,"to":100,"material":wood}]
                }))
                .unwrap();
                (wood.to_owned(), object)
            })
            .collect()
    }

    #[test]
    fn parallel_definitions_merge_all_materials_and_count_on_the_caller() {
        let objects = samples();
        assert!(!heavy(&objects));
        let before = BUILT.with(std::cell::Cell::get);
        let asked = parallel(&objects, &|_| true, 3).unwrap();
        assert_eq!(asked, objects.keys().map(|name| (name.clone(), true)).collect::<Materials>());
        assert_eq!(BUILT.with(std::cell::Cell::get) - before, objects.len());
    }

    #[test]
    fn parallel_definitions_report_the_first_error_and_never_publish_partial_success() {
        let objects = Shared::new(samples());
        let present = |name: &str| name == "Ash";
        let before = BUILT.with(std::cell::Cell::get);
        let why = parallel(&objects, &present, 3).unwrap_err();
        assert_eq!(BUILT.with(std::cell::Cell::get) - before, 2);
        assert!(why.starts_with("object `Birch`:"), "{why}");
        assert_eq!(check(&objects, None, &present), Err(why));
        assert!(passed(&objects, &|_| true).is_none());
    }
}
