//! Object definitions checked once. A definition's check builds every variant's geometry, most of what a whole check of a small
//! project takes, and a command seldom touches a definition: what stands in the same allocation as when it passed, or is equal
//! to what did, isn't built again. What passed is known by [`Identity`], which holds no definition.
use super::ObjectDefinition;
use crate::shared::{Identity, Shared};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, PoisonError};

pub(crate) type Objects = BTreeMap<String, ObjectDefinition>;

struct Passed {
    objects: Identity<Objects>,
    /// Every material the definitions asked for, and whether the project had it: the check's one question outside them.
    materials: BTreeMap<String, bool>,
}

/// How many projects' definitions are remembered: the open project's as its last edits left them, and what tests hold.
const KEPT: usize = 64;
static PASSED: Mutex<VecDeque<Passed>> = Mutex::new(VecDeque::new());

#[cfg(any(test, feature = "oracles"))]
thread_local! { pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The materials `objects` asked for when they passed, where the project answers the same now.
fn passed(objects: &Shared<Objects>, has_material: &dyn Fn(&str) -> bool) -> Option<BTreeMap<String, bool>> {
    let kept = PASSED.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |p: &&Passed| p.objects.is_of(objects) && p.materials.iter().all(|(m, had)| has_material(m) == *had);
    kept.iter().rev().find(same).map(|p| p.materials.clone())
}

/// [`ObjectDefinition::check_in`] of every definition, in order, but those known to pass: all of them where nothing changed
/// since they did, and those equal to `before`'s where `before` did.
pub(crate) fn check(
    objects: &Shared<Objects>,
    before: Option<&Shared<Objects>>,
    has_material: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;

    fn built(m: &Model, before: Option<&Model>) -> (usize, Result<(), String>) {
        BUILT.with(|n| n.set(0));
        let said = check(&m.objects, before.map(|b| &b.objects), &|k| m.materials.contains_key(k));
        (BUILT.with(std::cell::Cell::get), said)
    }

    /// A project of its own allocation, which no other test has checked.
    fn project() -> Model {
        let mut m = Model::new("t");
        let own: Objects = m.objects.iter().map(|(n, d)| (n.clone(), d.clone())).collect();
        m.objects = own.into();
        m
    }

    #[test]
    fn definitions_are_built_once_and_then_only_the_one_that_changed() {
        let first = project();
        let all = first.objects.len();
        assert!(all > 1);
        assert_eq!(built(&first, None), (all, Ok(())));
        assert_eq!(built(&first, None), (0, Ok(())));
        assert_eq!(built(&first.clone(), None), (0, Ok(())), "a copy holds the same definitions");
        let mut edited = first.clone();
        let name = edited.objects.keys().next().unwrap().clone();
        edited.objects.get_mut(&name).unwrap().localized_names.insert("en".into(), "Edited".into());
        assert_eq!(built(&edited, Some(&first)), (1, Ok(())));
        assert_eq!(built(&edited, None), (0, Ok(())));
        assert_eq!(built(&first, Some(&edited)), (0, Ok(())), "undo goes back to what passed");
    }

    #[test]
    fn a_definition_made_wrong_is_refused_after_the_project_passed() {
        let first = project();
        assert_eq!(built(&first, None).1, Ok(()));
        let mut wrong = first.clone();
        let (name, definition) = wrong.objects.iter_mut().next().unwrap();
        let name = name.clone();
        let twice = definition.parameters.first().cloned();
        definition.parameters.extend(twice);
        for before in [None, Some(&first)] {
            let error = built(&wrong, before).1.unwrap_err();
            assert!(error.starts_with(&format!("object `{name}`: ")), "{error}");
            assert_eq!(wrong.check().unwrap_err(), error, "it is never remembered as passed");
        }
    }

    #[test]
    fn a_material_taken_away_is_noticed_where_a_definition_names_it() {
        let mut m = project();
        assert_eq!(built(&m, None).1, Ok(()));
        let asked = passed(&m.objects, &|k| m.materials.contains_key(k)).unwrap();
        let used = asked.iter().find(|(_, had)| **had).map(|(k, _)| k.clone()).expect("a starter object names a material");
        m.materials.remove(&used);
        let (n, said) = built(&m, None);
        assert!(n > 0 && said.unwrap_err().contains(&used));
    }
}
