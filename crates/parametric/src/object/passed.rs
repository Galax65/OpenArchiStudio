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

/// [`ObjectDefinition::check_in`] of every definition, in order, but those known to pass: all of them where nothing changed
/// since they did, and those equal to `before`'s where `before` did.
pub fn check(objects: &Shared<Objects>, before: Option<&Shared<Objects>>, has_material: &dyn Fn(&str) -> bool) -> Result<(), String> {
    if passed(objects, has_material).is_some() {
        return Ok(());
    }
    let before = before.and_then(|b| Some((b, passed(b, has_material)?)));
    let asked = RefCell::new(before.as_ref().map(|(_, m)| m.clone()).unwrap_or_default());
    let ask = |m: &str| {
        let has = has_material(m);
        asked.borrow_mut().insert(m.to_owned(), has);
        has
    };
    for (name, definition) in objects {
        if before.as_ref().is_some_and(|(b, _)| b.get(name) == Some(definition)) {
            continue;
        }
        #[cfg(any(test, feature = "oracles"))]
        BUILT.with(|n| n.set(n.get() + 1));
        definition.check_in(&ask, &mut vec![name.clone()], &mut 0).map_err(|e| format!("object `{name}`: {e}"))?;
    }
    let mut kept = PASSED.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= KEPT {
        kept.pop_front();
    }
    kept.push_back(Passed { objects: objects.identity(), materials: asked.into_inner() });
    Ok(())
}
