//! Which inputs of a part stay editable. A script may need the value of some to go on, so those are held at the part's own.
use std::collections::BTreeSet;

use super::{Builder, MAIN_SIZES, MAX_FORMS, MAX_INPUTS, MAX_LOCALS, MAX_SYMBOLS, Result, blank, gdl};

/// How many inputs a part starts with. The others are given to it as long as its scripts still run.
const FEW: usize = 64;
/// How often to try giving inputs back.
const TRIES: usize = 10;

/// What a part's scripts came to with the inputs `held`.
pub(super) struct Found {
    pub builder: Builder,
    pub attempt: gdl::Attempt,
    pub notes: Vec<String>,
    pub held: BTreeSet<String>,
}

pub(super) type Run<'a> = &'a dyn Fn(BTreeSet<String>) -> Result<Found>;

/// Whether its plan has more marks than a model holds, those left out that only hide others.
pub(super) fn crowded(b: &Builder) -> bool {
    b.data["symbols"].as_array().is_some_and(|s| s.iter().filter(|mark| !blank(mark)).count() > MAX_SYMBOLS)
}

pub(super) fn exceeds_model(b: &Builder) -> bool {
    crowded(b)
        || b.data["forms"].as_array().is_some_and(|s| s.len() > MAX_FORMS)
        || b.shared.list.borrow().len() > MAX_LOCALS && b.formulas().len() > MAX_LOCALS
        || b.inputs(|_| true).len() > MAX_INPUTS && b.used().len() > MAX_INPUTS
}

impl Found {
    /// How far from whole it is.
    fn lacks(&self) -> (usize, usize) {
        let empty = |list: &str| usize::from(self.builder.is_empty(list));
        (self.attempt.stopped.iter().filter(|s| **s).count(), empty("forms") + empty("symbols"))
    }
}

/// The part `names` are the inputs of, with as many of them as let both scripts run to their end. `like` are the inputs held in
/// the same part with other values, which do as well here if they do at all.
pub(super) fn search(run: Run, names: &[String], like: Option<&BTreeSet<String>>) -> Result<Found> {
    if let Some(like) = like {
        let found = run(like.clone())?;
        if found.attempt.stopped == [false; 2] && !exceeds_model(&found.builder) {
            return Ok(found);
        }
    }
    let late = names.get(FEW..).unwrap_or_default().to_vec();
    let mut found = narrow(run, run(late.iter().cloned().collect())?)?;
    if late.is_empty() {
        return Ok(found);
    }
    // Give back those the scripts can go on without the value of, a group at a time. One that
    // stops them loses the inputs of the formula they stopped at, or is halved.
    let mut groups = std::collections::VecDeque::from([late]);
    for _ in 0..TRIES {
        let Some(mut group) = groups.pop_front() else { break };
        let next = run(found.held.iter().filter(|name| !group.contains(name)).cloned().collect())?;
        if next.lacks() <= found.lacks() && exceeds_model(&next.builder) <= exceeds_model(&found.builder) {
            found = next;
            continue;
        }
        let needs = next.builder.structural();
        let known = group.len();
        group.retain(|name| !needs.contains(name));
        if group.len() < known {
            groups.push_front(group);
        } else if known > 1 {
            let rest = group.split_off(known / 2);
            groups.extend([group, rest]);
        }
    }
    Ok(found)
}

/// Hold as few more inputs as let both scripts run to their end. Each round
/// adds those of one formula, and only a gain is kept.
fn narrow(run: Run, first: Found) -> Result<Found> {
    let start = first.held.clone();
    let limit = first.builder.limit * 8;
    let mut spent = first.builder.steps;
    let mut again = |held: &BTreeSet<String>| -> Result<_> {
        let next = run(held.clone())?;
        spent += next.builder.steps;
        Ok((next, spent < limit))
    };
    let mut needs = first.builder.structural();
    let (mut found, mut tried, mut more) = (first, start.clone(), true);
    for _ in 0..12 {
        if found.attempt.stopped == [false; 2] || needs.is_empty() || !more {
            break;
        }
        tried.extend(needs);
        let (next, left) = again(&tried)?;
        (needs, more) = (next.builder.structural(), left);
        if next.lacks() < found.lacks() {
            found = next;
        }
    }
    // Let go of those that turned out not to matter.
    let added: Vec<_> = found.held.difference(&start).cloned().collect();
    for name in added.iter().filter(|_| tried.len() > start.len() + 1) {
        if !more {
            break;
        }
        let mut fewer = found.held.clone();
        fewer.remove(name);
        let (next, left) = again(&fewer)?;
        more = left;
        if next.lacks() <= found.lacks() {
            found = next;
        }
    }
    // Every answer to every choice can be more than one object holds.
    // Keep the answers of the source and let the sizes follow. Then
    // only the main sizes, and then none.
    let mut chosen = found.held.clone();
    for stage in 0..3 {
        if !exceeds_model(&found.builder) || !more {
            break;
        }
        let known = chosen.len();
        chosen.extend(match stage {
            0 => found.builder.choices(),
            1 => found.builder.inputs(|name| !MAIN_SIZES.contains(&name)),
            _ => found.builder.inputs(|_| true),
        });
        if chosen.len() == known {
            continue;
        }
        let (next, left) = again(&chosen)?;
        more = left;
        if next.builder.has_geometry() && !exceeds_model(&next.builder) {
            found = next;
        }
    }
    Ok(found)
}
