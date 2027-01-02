//! Which inputs of a part stay editable. A script may need the value of some to go on, so those are held at the part's own.
use std::collections::BTreeSet;

use super::{Builder, MAIN_SIZES, MAX_FORMS, MAX_LOCALS, MAX_SYMBOLS, Result, blank, gdl, host};
mod rows;

/// How many inputs a part starts with. The others are given to it as long as its scripts still run.
const FEW: usize = 64;
/// How often to try giving inputs back.
const TRIES: usize = 10;
/// How many rounds hold the inputs of one formula each. A part that needs more has the inputs of all it asked for held at once.
const PATIENCE: usize = 4;
const ROUNDS: usize = 32;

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
    b.data["symbols"].as_array().is_some_and(|s| s.len() > MAX_SYMBOLS && s.iter().filter(|mark| !blank(mark)).nth(MAX_SYMBOLS).is_some())
}

impl Builder {
    /// Ask only where the alternate treatment of groups or the lower form
    /// limit can change the answer. Count checks in rejected attempts too.
    pub(super) fn testing_branches(&self) -> bool {
        if let Some(shape) = &self.shape {
            shape.probe_used.set(true);
        }
        self.branch_probe
    }

    pub(super) fn too_many_forms(&self, count: usize) -> bool {
        count > MAX_FORMS || count > BRANCH_FORMS && self.testing_branches()
    }
}

pub(super) fn exceeds_model(b: &Builder) -> bool {
    crowded(b)
        || b.data["forms"].as_array().is_some_and(|s| b.too_many_forms(s.len()))
        || b.shared.list.borrow().len() > MAX_LOCALS && b.formulas().len() > MAX_LOCALS
        || b.too_many_inputs()
}

impl Found {
    /// How far from whole it is.
    fn lacks(&self) -> (bool, usize, usize) {
        let empty = |list: &str| usize::from(self.builder.is_empty(list));
        let stops = self.attempt.stopped.iter().filter(|s| **s).count();
        let missing = empty("forms") + empty("symbols");
        // A switch can hide the entire drawing. Finishing that branch is
        // of no use if finish() would subsequently reject the definition.
        (missing == 2 && !(self.builder.opening && stops == 0), stops, missing)
    }
}

/// A large part may have independent controls for the outline and for
/// optional accessories. Expanding the mesh or every wall recess at once
/// can exhaust the script before any of the accessories are reached.
/// Remember the inputs of those decisions during structural selection.
#[derive(Clone, Default)]
pub(super) struct Structure {
    probe_used: std::rc::Rc<std::cell::Cell<bool>>,
    decisions: std::rc::Rc<std::cell::RefCell<BTreeSet<String>>>,
    opening: std::rc::Rc<std::cell::RefCell<BTreeSet<String>>>,
    spare: std::rc::Rc<std::cell::Cell<bool>>,
    plan: std::rc::Rc<std::cell::RefCell<Option<BTreeSet<String>>>>,
    oversized: std::rc::Rc<std::cell::Cell<Option<BTreeSet<String>>>>,
    richer: std::rc::Rc<std::cell::Cell<Option<BTreeSet<String>>>>,
}

impl Structure {
    pub(super) fn record(&self, b: &Builder, formula: &str) {
        self.defer(b, formula);
    }

    /// Remember only names from a rejected branch with a completed view
    /// containing more geometry. The other script may stop before the
    /// controlling dimensions have been isolated.
    fn remember_view(&self, found: &Found, next: &Found, needs: &[String]) {
        let key = if next.attempt.stopped[0] { "symbols" } else { "forms" };
        let count = |b: &Builder| b.data[key].as_array().map_or(0, Vec::len);
        if count(&next.builder) > count(&found.builder) {
            let mut used = next.builder.used();
            used.retain(|name| found.held.contains(name) && (!next.attempt.stopped[1] || !needs.contains(name)));
            if used.len() > 1 {
                self.richer.set(Some(used));
            }
        }
    }

    fn recheck_view(&self, replay: Run, restored: Found) -> Found {
        if self.spare.get()
            && let Some(mut group) = self.richer.take()
        {
            group.retain(|name| restored.held.contains(name));
            if group.len() > 1
                && let Ok(next) = replay(restored.held.difference(&group).cloned().collect())
                && keeps_opening(&restored, &next)
                && preserves(&restored.builder, &next.builder, &group)
            {
                return next;
            }
        }
        restored
    }

    pub(super) fn defer(&self, b: &Builder, formula: &str) -> bool {
        let read = b.shared.reads(vec![formula]);
        let inputs = b.inputs(|name| read.contains(name));
        if inputs.is_empty() {
            return false;
        }
        self.decisions.borrow_mut().extend(inputs);
        true
    }

    /// Structural previews can duplicate a whole body at each conditional
    /// face. The ordinary pass can express the same choices as coordinates.
    /// Keep only the input names from an oversized preview, never its bodies.
    fn recheck_row(&self, run: Run, found: Found) -> Found {
        let Some(held) = self.oversized.take() else { return found };
        if host_cuts(&found.builder) != 0 || !held.is_disjoint(&found.builder.used()) {
            return found;
        }
        let released = found.held.difference(&held).cloned().collect::<BTreeSet<_>>();
        if !released.is_empty()
            && let Ok(next) = run(held)
            && next.attempt.stopped == [false; 2]
            && host_cuts(&next.builder) == 0
            && next.builder.unset.borrow().is_subset(&found.builder.unset.borrow())
            && !exceeds_model(&next.builder)
            && preserves(&found.builder, &next.builder, &released)
        {
            return next;
        }
        found
    }
}

type Draw<'a> = &'a dyn Fn(BTreeSet<String>, bool, bool, Option<Structure>) -> Result<Found>;

/// Placements use their actual host. Only an opening with delegated
/// dimensions may defer a moving row while selecting its controls.
fn placed_views(run: Draw, names: &[String], pens: &[String], like: Option<&BTreeSet<String>>, counts: Option<Structure>) -> Result<Found> {
    // The first trial of a previous placement already has a selected
    // topology. If it fails, search afresh with deferred row counts.
    let inherited = std::cell::Cell::new(like.is_some());
    let draw = |held, probe, both| run(held, probe, both, if inherited.take() { None } else { counts.clone() });
    let selected = select(&draw, names, pens, like)?;
    Ok(follow_wall(&|held| draw(held, false, true), selected))
}

/// Look for a common topology first. This is only an input selection:
/// replay the real script without the probe before accepting a result.
/// Placements start with the actual host, never a library preview.
pub(super) fn solve(
    run: Draw,
    names: &[String],
    pens: &[String],
    like: Option<&BTreeSet<String>>,
    placed: bool,
    loaded: &gdl::Loaded,
) -> Result<Found> {
    if placed {
        return placed_views(run, names, pens, like, None);
    }
    let full = |held, probe, both| run(held, probe, both, None);
    let ordinary = || select(&full, names, pens, like);
    if like.is_some() || names.is_empty() {
        return ordinary();
    }
    let shape = Structure::default();
    let preview = |held, probe, both| run(held, probe, both, Some(shape.clone()));
    let candidate = select(&preview, names, pens, None);
    if shape.decisions.borrow().is_empty() {
        return candidate;
    }
    let Ok(candidate) = candidate else { return ordinary() };
    if candidate.attempt.stopped.contains(&true) || !candidate.builder.has_geometry() || exceeds_model(&candidate.builder) {
        return ordinary();
    }
    let Ok(actual) = full(candidate.held.clone(), false, true) else { return ordinary() };
    if !complete_replay(&candidate, &actual) {
        return ordinary();
    }
    // A structural control remains editable whenever both views and
    // all controls already found survive the expansion with it released.
    let restore = actual.held.intersection(&shape.decisions.borrow()).cloned().collect();
    let replay = |held| full(held, false, true);
    // The preview may have requested an entire formula to size an array.
    // The complete scripts can instead ask for just its structural terms.
    let spare = shape.spare.get() && !shape.opening.borrow().is_empty() && host_cuts(&actual.builder) > 0;
    let lengths = std::cell::RefCell::new(None);
    let observe = |held| {
        let next = replay(held)?;
        if spare && next.attempt.stopped.contains(&true) {
            free_lengths(&mut lengths.borrow_mut(), &next.builder);
        }
        Ok(next)
    };
    let actual = expand(&observe, actual, restore);
    let spare = |held| {
        shape.spare.set(false);
        replay(held)
    };
    let actual = shape.recheck_row(&spare, actual);
    // A sill or reveal can be impossible in a fixed-topology preview even
    // though its complete script can vary the cut. Only retry inputs read
    // by the opening, with the full views and all their controls required.
    let opening = actual.held.intersection(&shape.opening.borrow()).cloned().collect();
    let mut lengths = lengths.take().unwrap_or_default();
    lengths.retain(|name| actual.held.contains(name));
    let restored = restore_cut(&replay, actual, opening, lengths, |held| {
        let Some(mut plan) = shape.plan.take() else { return BTreeSet::new() };
        let (decisions, cuts) = (shape.decisions.borrow(), shape.opening.borrow());
        plan.retain(|name| held.contains(name) && !decisions.contains(name) && !cuts.contains(name));
        let switches = loaded.plan_switches(plan);
        if !switches.is_empty() {
            shape.spare.set(false);
        }
        switches
    });
    Ok(shape.recheck_view(&spare, restored))
}

/// The first failed group includes all proposed controls. Later attempts
/// can only rule out more of its dimensions, never add unrelated ones.
fn free_lengths(slot: &mut Option<BTreeSet<String>>, b: &Builder) {
    let lengths = slot.get_or_insert_with(|| {
        b.data["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["kind"] == "length")
            .filter_map(|p| p["name"].as_str().filter(|n| n.starts_with("Input_")).map(str::to_owned))
            .collect()
    });
    if !lengths.is_empty() {
        let blocked = requested(b);
        lengths.retain(|name| !blocked.contains(name));
    }
}

fn restore_cut(
    run: Run,
    found: Found,
    mut released: BTreeSet<String>,
    mut lengths: BTreeSet<String>,
    plan: impl FnOnce(&BTreeSet<String>) -> BTreeSet<String>,
) -> Found {
    if released.is_empty() || host_cuts(&found.builder) == 0 {
        return found;
    }
    let keeps = |next: &Found, group: &BTreeSet<String>| {
        next.held.is_subset(&found.held)
            && host_cuts(&next.builder) >= host_cuts(&found.builder)
            && next.builder.unset.borrow().is_subset(&found.builder.unset.borrow())
            && !exceeds_model(&next.builder)
            && preserves(&found.builder, &next.builder, group)
    };
    let mut budget = found.builder.limit;
    let mut model_stopped = true;
    for pass in 0..PATIENCE {
        let held = found.held.difference(&released).cloned().collect();
        let Ok(next) = run(held) else { return found };
        model_stopped &= next.attempt.stopped[0];
        if next.attempt.stopped == [false; 2] {
            if !keeps(&next, &released) {
                return found;
            }
            // Only a remaining cut trial may release dimensions that
            // were held alongside the controls of this opening.
            lengths.retain(|name| next.held.contains(name));
            budget = budget.saturating_sub(next.builder.steps);
            if lengths.is_empty() || pass + 1 == PATIENCE || budget == 0 || budget < next.builder.steps {
                return next;
            }
            let mut selected = next;
            if let Ok(other) = run(selected.held.difference(&lengths).cloned().collect())
                && other.builder.steps <= budget
                && keeps_opening(&selected, &other)
                && preserves(&selected.builder, &other.builder, &lengths)
            {
                selected = other;
            }
            // The independent plan uses only the round saved in narrow.
            let group = plan(&selected.held);
            return restore_plan(run, selected, group);
        }
        budget = budget.saturating_sub(next.builder.steps);
        let blocked = next.builder.structural();
        let count = released.len();
        released.retain(|name| !blocked.contains(name));
        if budget == 0 || count == released.len() || released.is_empty() {
            return found;
        }
    }
    // The full cut retries are spent. A spare round from narrow can
    // still recover an independent plan without changing the model.
    if !model_stopped {
        return found;
    }
    let group = plan(&found.held);
    restore_plan(run, found, group)
}

fn restore_plan(run: Run, found: Found, group: BTreeSet<String>) -> Found {
    if !group.is_empty()
        && let Ok(next) = run(found.held.difference(&group).cloned().collect())
        && keeps_opening(&found, &next)
        && preserves(&found.builder, &next.builder, &group)
        && next.builder.data["forms"] == found.builder.data["forms"]
    {
        let mut formulas = Vec::new();
        super::texts(&found.builder.data["forms"], &mut formulas);
        if found.builder.shared.reads(formulas).iter().all(|n| found.builder.shared.formula(n) == next.builder.shared.formula(n)) {
            return next;
        }
    }
    found
}

/// A previous placement may have needed a fixed thickness to complete a branch.
/// A different host can let the same object follow the wall on subsequent edits.
/// Give just that input one complete replay, including the plan and all its cuts.
fn follow_wall(run: Run, found: Found) -> Found {
    if !found.held.contains(host::WALL) || found.attempt.stopped.contains(&true) {
        return found;
    }
    let prior = host_cuts(&found.builder);
    if prior == 0 {
        return found;
    }
    let retry = |held| {
        let next = run(held)?;
        let b = &next.builder;
        // The native host adds Face and Wall_Thickness after selecting inputs.
        if host_cuts(b) != prior || b.shared.list.borrow().len() + 2 > MAX_LOCALS {
            return Err("wall cut changed or exceeded the local formula limit".into());
        }
        Ok(next)
    };
    expand(&retry, found, vec![host::WALL.to_owned()])
}

/// A placed part can inherit a large block of fixed inputs. Try one
/// independent wall offset only after the complete views were selected.
/// A source hint alone never makes a placement editable.
pub(super) fn restore_offset(run: Run, found: &mut Found, loaded: &gdl::Loaded) -> Option<String> {
    if found.attempt.stopped.contains(&true) || host_cuts(&found.builder) == 0 {
        return None;
    }
    let name = loaded.cut_offset(&found.held)?;
    let mut held = found.held.clone();
    held.remove(&name);
    let mut next = run(held).ok()?;
    let a = &found.builder;
    let b = &next.builder;
    let input = b.data["parameters"].as_array()?.iter().find(|p| p["name"] == name && p["kind"] == "length")?;
    let mm = input["value"].as_f64()?;
    if next.held.len() + 1 != found.held.len()
        || next.held.contains(&name)
        || found.attempt.depth != next.attempt.depth
        || found.attempt.dialog != next.attempt.dialog
        || found.attempt.stored != next.attempt.stored
        || a.size_sources != b.size_sources
        || !a.data["parameters"].as_array()?.iter().eq(b.data["parameters"].as_array()?.iter().filter(|p| p["name"] != name))
        || !keeps_opening(found, &next)
        || !preserves(a, b, &BTreeSet::from([name.clone()]))
        || !b.same_profile_geometry(a, &name, mm)
    {
        return None;
    }
    for note in &found.notes {
        if !next.notes.contains(note) {
            next.notes.push(note.clone());
        }
    }
    *found = next;
    Some(name)
}

fn host_cuts(b: &Builder) -> usize {
    b.data["forms"].as_array().into_iter().flatten().filter(|f| f["cuts"] == "host").count()
}

fn host_inputs(b: &Builder) -> Vec<String> {
    let mut formulas = Vec::new();
    for form in b.data["forms"].as_array().into_iter().flatten().filter(|f| f["cuts"] == "host") {
        super::texts(form, &mut formulas);
    }
    if formulas.is_empty() {
        return Vec::new();
    }
    let read = b.shared.reads(formulas);
    b.inputs(|name| read.contains(name))
}

/// One pass per class of changed inputs, sharing a single script allowance
/// across the revision. A different table is evidence to retry an input, not
/// evidence that a frozen value can be replaced in the emitted coordinates.
pub(super) fn varying_inputs(
    run: &dyn Fn(BTreeSet<String>, usize) -> Result<Found>,
    found: &mut Found,
    whole: &Builder,
    changed: &BTreeSet<String>,
    part: &crate::Part,
) -> BTreeSet<String> {
    let mut recovered = BTreeSet::new();
    if found.attempt.stopped.contains(&true) || !found.builder.has_geometry() || found.held.is_disjoint(changed) {
        return recovered;
    }
    let mut groups = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
    let mut angles = BTreeSet::new();
    for p in whole.data["parameters"].as_array().into_iter().flatten() {
        let Some(key) = p["name"].as_str().filter(|key| found.held.contains(*key) && changed.contains(*key)) else { continue };
        let rank = match p["kind"].as_str() {
            Some("length") if MAIN_SIZES.contains(&key) => 0,
            Some("angle") if part.is_opening() => {
                angles.insert(key.to_owned());
                1
            }
            Some("length" | "number" | "angle") => 1,
            Some("integer" | "yesno") => 2,
            _ => continue,
        };
        groups[rank].insert(key.to_owned());
    }
    let mut left = found.builder.limit;
    for mut release in groups.into_iter().filter(|group| !group.is_empty()) {
        if left < found.builder.steps {
            break;
        }
        let held = found.held.difference(&release).cloned().collect();
        let Ok(mut next) = run(held, left) else { break };
        left = left.saturating_sub(next.builder.steps);
        // A stopped drawing has only read a prefix. Its unused fields may
        // control the missing geometry. Restore the inputs of the failing
        // expression first, then inspect dependencies in the complete views.
        if next.attempt.stopped.contains(&true) && release.len() > 1 {
            let blocked = BTreeSet::from_iter(next.builder.structural());
            // A stopped cut can read both a bounded count and a second
            // count whose range the parameter script has not reached yet.
            // First hold just those for which no interval is known. A full
            // replay still has to retain the drawings and all prior controls.
            if let Some(limits) = &next.builder.shared.limits {
                let without: BTreeSet<_> = release.intersection(&blocked).filter(|k| !limits.bounds.contains_key(*k)).cloned().collect();
                if !without.is_empty() && without.len() < release.intersection(&blocked).count() && left >= found.builder.steps {
                    let held = found.held.difference(&release).chain(&without).cloned().collect();
                    let Ok(replay) = run(held, left) else { break };
                    left = left.saturating_sub(replay.builder.steps);
                    if !replay.attempt.stopped.contains(&true) {
                        release.retain(|k| !without.contains(k));
                        next = replay;
                    }
                }
            }
        }
        if next.attempt.stopped.contains(&true) && release.len() > 1 {
            let blocked = next.builder.structural();
            let count = release.len();
            release.retain(|name| !blocked.contains(name));
            if release.is_empty() || release.len() == count || left < found.builder.steps {
                continue;
            }
            let held = found.held.difference(&release).cloned().collect();
            let Ok(replay) = run(held, left) else { break };
            left = left.saturating_sub(replay.builder.steps);
            next = replay;
        }
        // A group can include an unused companion (e.g. the setting of
        // a second leaf). Check the actual dependencies and replay with
        // all the unused companions fixed again before sharing a result.
        if !next.attempt.stopped.contains(&true) && release.len() > 1 {
            let used = next.builder.used();
            if !used.is_superset(&release) && !used.is_disjoint(&release) && left >= found.builder.steps {
                release.retain(|name| used.contains(name));
                let held = found.held.difference(&release).cloned().collect();
                let Ok(replay) = run(held, left) else { break };
                left = left.saturating_sub(replay.builder.steps);
                next = replay;
            }
        }
        // A reveal can stop the cut twice, first on its direction and
        // then on a depth. The leaf angles may still be independent.
        // Spend at most one remaining replay on those angles and require
        // the same geometry in both drawings at the placed settings.
        let angles_only = next.attempt.stopped.contains(&true);
        if angles_only {
            if left < found.builder.steps || release.is_disjoint(&angles) {
                continue;
            }
            let blocked = next.builder.structural();
            let count = release.len();
            release.retain(|key| angles.contains(key) && !blocked.contains(key));
            if release.is_empty() || release.len() == count {
                continue;
            }
            let held = found.held.difference(&release).cloned().collect();
            let Ok(replay) = run(held, left) else { break };
            left = left.saturating_sub(replay.builder.steps);
            next = replay;
        }
        let (a, b) = (&found.builder, &next.builder);
        if next.attempt.depth != found.attempt.depth
            || next.attempt.dialog != found.attempt.dialog
            || next.attempt.stored != found.attempt.stored
            || a.size_sources != b.size_sources
            || next.notes.iter().any(|note| !found.notes.contains(note))
            || !compatible_opening(found, &next)
            || if has_runs(b) { !rows::same_rows(part, found, &next) } else { smaller(a, b) }
            || !keeps_plan(a, b)
            || !b.used().is_superset(&release)
            || !keeps_view_controls(a, b)
            || angles_only && !rows::same_geometry(part, found, &next)
        {
            continue;
        }
        recovered.extend(release);
        *found = next;
    }
    recovered
}

/// Retry companions of a placed array only after the row counts and
/// profile heights have been selected. No candidate can hold an earlier
/// control, change the placed geometry or replace a missing view.
pub(super) fn row_profiles(
    run: &dyn Fn(BTreeSet<String>, usize) -> Result<Found>,
    found: &mut Found,
    part: &crate::Part,
    names: Vec<String>,
) -> BTreeSet<String> {
    let mut left = found.builder.limit;
    let mut restored = BTreeSet::new();
    if found.attempt.stopped.contains(&true) || host_cuts(&found.builder) == 0 {
        return restored;
    }
    // The members of one profile usually change together. Try that
    // drawing once. Reserve at least half the allowance for individual
    // controls if a single incompatible setting spoils the group.
    let names: Vec<_> = names.into_iter().take(6).filter(|k| found.held.contains(k)).collect();
    let batch = (names.len() > 1 && left / 2 >= found.builder.steps).then(|| names.iter().cloned().collect::<BTreeSet<_>>());
    for keys in batch.into_iter().chain(names.into_iter().map(|name| BTreeSet::from([name]))) {
        if left < found.builder.steps {
            break;
        }
        let all = keys.len() > 1;
        let allowance = if all { left / 2 } else { left };
        let held = found.held.difference(&keys).cloned().collect();
        let Ok(next) = run(held, allowance) else {
            if all {
                left -= allowance;
                continue;
            }
            break;
        };
        left = left.saturating_sub(next.builder.steps);
        let (a, b) = (&found.builder, &next.builder);
        if !compatible_opening(found, &next)
            || next.attempt.depth != found.attempt.depth
            || next.attempt.dialog != found.attempt.dialog
            || next.attempt.stored != found.attempt.stored
            || next.notes != found.notes
            || a.size_sources != b.size_sources
            || a.plan_valid_if != b.plan_valid_if
            || a.edge_valid_if != b.edge_valid_if
            || a.shared.limits.as_ref().is_some_and(|prior| b.shared.limits.as_ref().is_none_or(|next| !next.covers(prior, &a.used())))
            || !preserves(a, b, &keys)
            || all && !b.used().is_superset(&keys)
            || !keeps_view_controls(a, b)
            || !rows::same_rows(part, found, &next)
        {
            continue;
        }
        restored.extend(keys);
        *found = next;
        if all {
            break;
        }
    }
    restored
}

/// A control can survive in the model yet disappear from the plan or vice
/// versa. Check the dependencies of each drawing through its own locals.
pub(super) fn keeps_view_controls(before: &Builder, after: &Builder) -> bool {
    let controls = |b: &Builder, keys: &[&str]| {
        let mut formulas = Vec::new();
        for &key in keys {
            super::texts(&b.data[key], &mut formulas);
        }
        let reads = b.shared.reads(formulas);
        let mut inputs: BTreeSet<_> = b.inputs(|k| reads.contains(k)).into_iter().collect();
        inputs.extend(b.named.keys().chain(b.lettering.inputs.keys()).filter(|k| reads.contains(*k)).cloned());
        if b.paired_minima.is_some() && inputs.contains("Width") {
            inputs.insert("Height".into());
        }
        inputs
    };
    let keeps = |keys: &[&str]| {
        let prior = controls(before, keys);
        prior.is_empty() || prior.is_subset(&controls(after, keys))
    };
    (before.is_empty("forms") || keeps(&["forms"]))
        && keeps(&["symbols", "plan_forms"])
        && (before.is_empty("plan_points") || keeps(&["plan_points"]))
}

/// A placed opening can need a moving row for its final dimensions but lose
/// independent controls while the search is still selecting those dimensions.
/// Only ask about counts here, never the library preview's meshes or wall cuts.
pub(super) fn opening_counts(run: Draw, names: &[String], pens: &[String], like: Option<&BTreeSet<String>>) -> Result<Found> {
    let counts = Structure::default();
    let selected = placed_views(run, names, pens, like, Some(counts.clone()));
    if counts.decisions.borrow().is_empty() {
        return selected;
    }
    // A row at its fixed count can itself be too large. In that case the
    // native array may be the only way to draw the part within the limits.
    let found = match selected {
        Ok(found) if found.attempt.stopped == [false; 2] && found.builder.has_geometry() && !exceeds_model(&found.builder) => found,
        _ => return placed_views(run, names, pens, like, None),
    };
    let release: BTreeSet<_> = found.held.intersection(&counts.decisions.borrow()).cloned().collect();
    if !release.is_empty()
        && let Ok(next) = run(found.held.difference(&release).cloned().collect(), false, true, None)
        && keeps_opening(&found, &next)
        && preserves(&found.builder, &next.builder, &release)
    {
        return Ok(next);
    }
    Ok(found)
}

/// Retain the original definition until the limits and access of both sizes are known.
pub(super) fn linked_axes(part: &crate::Part, before: &Found, mut after: Found) -> Option<(serde_json::Value, [String; 2])> {
    let b = &after.builder;
    if b.paired_minima.is_none()
        || !compatible_opening(before, &after)
        || before.attempt.depth != after.attempt.depth
        || before.attempt.dialog != after.attempt.dialog
        || before.attempt.stored != after.attempt.stored
        || !b.plan_valid_if.is_empty()
        || !before.builder.plan_valid_if.is_empty()
        || !b.used().contains("Width")
        || !keeps_plan(&before.builder, b)
        || !keeps_view_controls(&before.builder, b)
        || !rows::same_cut_rows(part, before, &after)
    {
        return None;
    }
    let minima = after.builder.paired_minima.take()?;
    after.builder.keep_plan_points(&mut after.notes);
    let mut def = after.builder.finish().ok()?;
    let depth = &after.attempt.depth;
    super::geometry_inputs(&mut def, depth);
    host::stand(&mut def, part, depth, &after.held, [None, None]).ok()?;
    Some((def, minima))
}

fn keeps_opening(found: &Found, next: &Found) -> bool {
    compatible_opening(found, next) && !smaller(&found.builder, &next.builder)
}

fn compatible_opening(found: &Found, next: &Found) -> bool {
    complete_replacement(found, next) && host_cuts(&found.builder) == host_cuts(&next.builder)
}

fn complete_replacement(found: &Found, next: &Found) -> bool {
    next.held.is_subset(&found.held) && complete_drawings(found, next)
}

fn complete_drawings(found: &Found, next: &Found) -> bool {
    let b = &next.builder;
    next.attempt.stopped == [false; 2]
        && b.unset.borrow().is_subset(&found.builder.unset.borrow())
        && b.shared.list.borrow().len() + 2 <= MAX_LOCALS
        && !exceeds_model(b)
}

/// The selected object and its proposed parametric version may have
/// postponed different texture projections during the search.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SizeReplay {
    Draft,
    Profiles,
    Project,
    Reference,
}

fn has_runs(b: &Builder) -> bool {
    b.profile_trial
        && b.data["forms"]
            .as_array()
            .is_some_and(|forms| forms.iter().any(|f| f.get("radial").is_some() || f.get("profile_rows").is_some()))
}

/// One bounded attempt after the ordinary size pass. A shorter list of
/// forms can only replace the reference after comparing each occurrence.
pub(super) fn follow_profiles(run: &dyn Fn(BTreeSet<String>, SizeReplay) -> Result<Found>, found: Found, part: &crate::Part) -> Found {
    let old = &found.builder;
    if found.attempt.stopped.contains(&true) || host_cuts(old) == 0 || old.size_sources.iter().any(Option::is_some) {
        return found;
    }
    let used = old.used();
    let missing = ["Width", "Height"].into_iter().filter(|name| !used.contains(*name)).collect::<Vec<_>>();
    if missing.is_empty() {
        return found;
    }
    let held = found.held.iter().filter(|key| !missing.contains(&key.as_str())).cloned().collect();
    let Ok(next) = run(held, SizeReplay::Profiles) else { return found };
    let b = &next.builder;
    if !has_runs(b)
        || !compatible_opening(&found, &next)
        || !complete_replay(&found, &next)
        || next.attempt.depth != found.attempt.depth
        || next.attempt.dialog != found.attempt.dialog
        || next.attempt.stored != found.attempt.stored
        || b.plan_valid_if != old.plan_valid_if
        || b.edge_valid_if != old.edge_valid_if
        || !host_inputs(b).iter().any(|name| missing.contains(&name.as_str()))
        || !rows::same_cut_rows(part, &found, &next)
    {
        return found;
    }
    next
}

/// The parameter script can drive two previously unused nominal sizes.
/// A variable contour count may prevent translation of one axis alone.
/// Keep just that axis at the placement value, only if no drawing, snap or
/// automatic host cut used it. Compare the complete result before switching.
fn independent_axis(
    run: &dyn Fn(BTreeSet<String>, SizeReplay) -> Result<Found>,
    found: &Found,
    failed: &Found,
    part: &crate::Part,
) -> Option<Found> {
    if !part.is_opening() || !failed.attempt.stopped.contains(&true) || !failed.builder.size_trial {
        return None;
    }
    let old = &found.builder;
    let used = old.used();
    if used.contains("Width") || used.contains("Height") || old.size_sources.iter().any(Option::is_some) {
        return None;
    }
    let read = requested(&failed.builder);
    let (fixed, live) = match (read.contains("Width"), read.contains("Height")) {
        (true, false) => ("Width", "Height"),
        (false, true) => ("Height", "Width"),
        _ => return None,
    };
    let unconditional_cut = |b: &Builder| {
        b.data["forms"].as_array().is_some_and(|forms| forms.iter().any(|f| f["cuts"] == "host" && f.get("visible").is_none()))
    };
    if !unconditional_cut(old) || old.shared.reads(vec![&found.attempt.depth]).contains(fixed) {
        return None;
    }
    let mut held = found.held.clone();
    held.remove(live);
    held.insert(fixed.into());
    let next = run(held.clone(), SizeReplay::Draft).ok()?;
    let b = &next.builder;
    if next.held != held
        || !complete_drawings(found, &next)
        || next.attempt.depth != found.attempt.depth
        || next.attempt.dialog != found.attempt.dialog
        || next.attempt.stored != found.attempt.stored
        || b.plan_valid_if != old.plan_valid_if
        || b.edge_valid_if != old.edge_valid_if
        || b.size_sources != old.size_sources
        || !unconditional_cut(b)
        || !host_inputs(b).iter().any(|name| name == live)
        || !keeps_plan(old, b)
        || !keeps_view_controls(old, b)
        || !rows::same_cut_rows(part, found, &next)
    {
        return None;
    }
    Some(next)
}

/// Replay the final controls for a placed opening or a size-driven array.
/// Unused dimensions can be held by the search or supplied to a macro
/// without reaching the drawing. A missing dimension cannot be restored.
pub(super) fn follow_sizes(run: &dyn Fn(BTreeSet<String>, SizeReplay) -> Result<Found>, found: Found, part: &crate::Part) -> Found {
    if found.attempt.stopped.contains(&true) || found.builder.is_empty("forms") {
        return found;
    }
    let before = found.builder.used();
    let sizes: &[&str] = if part.is_opening() { &["Width", "Height"] } else { &["Width", "Height", "Depth"] };
    let needs_size = |name: &str| sizes.contains(&name) && !before.contains(name);
    if !found.held.iter().any(|name| needs_size(name)) && found.builder.inputs(needs_size).is_empty() {
        return found;
    }
    let held = found.held.iter().filter(|name| !sizes.contains(&name.as_str())).cloned().collect();
    let Ok(next) = run(held, SizeReplay::Draft) else { return found };
    if !complete_replacement(&found, &next) {
        return independent_axis(run, &found, &next, part).unwrap_or(found);
    }
    let b = &next.builder;
    let after = b.used();
    let restored = sizes.iter().enumerate().any(|(i, &name)| {
        let source = b.size_sources.get(i).and_then(Option::as_ref);
        !before.contains(name) && (after.contains(name) || source.is_some_and(|driver| after.contains(driver)))
    });
    if !restored
        || !part.is_opening() && !rows::same_geometry(part, &found, &next)
        || !after.is_superset(&before)
        || !keeps_plan(&found.builder, b)
    {
        return found;
    }
    // A settings replay must preserve the frame and every active solid,
    // cut and mark, even when both drawings have the same size.
    let (prior, cuts) = (host_cuts(&found.builder), host_cuts(b));
    if (b.size_choices || prior != cuts)
        && (found.attempt.depth != next.attempt.depth
            || found.attempt.dialog != next.attempt.dialog
            || found.attempt.stored != next.attempt.stored
            || found.builder.plan_valid_if != b.plan_valid_if
            || found.builder.edge_valid_if != b.edge_valid_if
            || !keeps_view_controls(&found.builder, b))
    {
        return found;
    }
    if prior != cuts {
        // A variable head can require more cut contours in other size
        // intervals. Confirm a real cut and every active solid, mark and
        // projection at this placement. Never substitute by count alone.
        return if part.is_opening() && cuts > prior && !smaller(&found.builder, b) && rows::same_cut_rows(part, &found, &next) {
            next
        } else {
            found
        };
    }
    if !b.ordered_plan && !smaller(&found.builder, b) && (!b.size_choices || rows::same_rows(part, &found, &next)) {
        return next;
    }
    if !keeps_view_controls(&found.builder, b) {
        return found;
    }
    let project = |prior: &Found, mode| {
        if prior.builder.deferred_projection != Some(true) {
            return None;
        }
        let full = run(prior.held.clone(), mode).ok()?;
        (full.held == prior.held
            && compatible_opening(prior, &full)
            && full.attempt.depth == prior.attempt.depth
            && full.attempt.dialog == prior.attempt.dialog
            && full.attempt.stored == prior.attempt.stored
            && gdl::adds_projections(&prior.builder, &full.builder))
        .then_some(full)
    };
    let mut proof = rows::coverage(part, &found, &next);
    let next = if proof == Some(rows::Proof::NeedsProjections) {
        let Some(full) = project(&next, SizeReplay::Project) else { return found };
        if !compatible_opening(&found, &full) || !keeps_view_controls(&found.builder, &full.builder) {
            return found;
        }
        proof = rows::coverage(part, &found, &full);
        full
    } else {
        next
    };
    // Only the reference lacks axes now. Require its own full drawing to
    // restore them in place, then compare every active map a final time.
    if proof == Some(rows::Proof::NeedsReference)
        && let Some(reference) = project(&found, SizeReplay::Reference)
        && keeps_view_controls(&reference.builder, &next.builder)
    {
        proof = rows::coverage(part, &reference, &next);
    }
    if proof == Some(rows::Proof::Complete) { next } else { found }
}

/// Estimate how many alternatives are worth expanding before picking the
/// structural inputs. A large object may exceed this size even on one path.
/// Only the full evaluation decides whether its geometry can be kept.
pub(super) const BRANCH_FORMS: usize = 1024;

/// A large expansion may finish by baking an unrelated dimension or may
/// exhaust its script budget. Try a more compact set of *branches* as well.
/// Re-evaluate the selected inputs with the ordinary limits in both cases.
pub(super) fn select(
    run: &dyn Fn(BTreeSet<String>, bool, bool) -> Result<Found>,
    names: &[String],
    pens: &[String],
    like: Option<&BTreeSet<String>>,
) -> Result<Found> {
    let expanded = std::cell::Cell::new(false);
    let opening = std::cell::RefCell::new(BTreeSet::new());
    let primary = |held| {
        let candidate = run(held, false, false)?;
        let b = &candidate.builder;
        // A later operation may stop an otherwise valid cut of the host.
        // Remember only the names used by those cuts, never the incomplete
        // geometry. They will be tried again in the complete script.
        if like.is_none() && candidate.attempt.stopped.contains(&true) {
            opening.borrow_mut().extend(host_inputs(b));
        }
        if b.data["forms"].as_array().is_some_and(|forms| forms.len() > BRANCH_FORMS)
            || b.data["symbols"].as_array().is_some_and(|marks| {
                marks.len() > BRANCH_FORMS && marks.iter().filter(|m| m["text"].is_null()).take(BRANCH_FORMS + 1).count() > BRANCH_FORMS
            })
        {
            expanded.set(true);
        }
        Ok(candidate)
    };
    let full = search(&primary, names, pens, like)?;
    if let Some(shape) = &full.builder.shape {
        shape.opening.borrow_mut().extend(opening.borrow().iter().cloned());
    }
    if full.held.is_empty() || like.is_some() && full.attempt.stopped == [false; 2] {
        return Ok(full);
    }
    let restore_controls = |found: Found, names| {
        let complete = found.attempt.stopped == [false; 2];
        expand(&|held| run(held, false, complete), found, names)
    };
    if !expanded.get() {
        let restore = opening.borrow().intersection(&full.held).cloned().collect();
        return Ok(restore_controls(full, restore));
    }
    // Both searches start from the same controls. If the first never
    // consulted the probe, the second would repeat the same requests and
    // return exactly full.held. Preserve the replay for any spare round:
    // it can affect which inputs are restored across searches.
    if like.is_none() && full.builder.shape.as_ref().is_some_and(|shape| !shape.probe_used.get() && !shape.spare.get()) {
        return Ok(full);
    }
    let trial = search(&|held| run(held, true, false), names, pens, None);
    let Ok(trial) = trial else { return Ok(full) };
    if trial.held == full.held || trial.lacks() > full.lacks() || exceeds_model(&trial.builder) {
        return Ok(full);
    }
    let Ok(other) = run(trial.held, false, false) else { return Ok(full) };
    if other.lacks() > full.lacks() || exceeds_model(&other.builder) || !other.builder.has_geometry() {
        return Ok(full);
    }
    // A compact set of branches may give back a dimension that the expanded
    // set bakes in. Do not trade a working view or its captions for it.
    if !keeps_views(&full.builder, &other.builder) {
        return Ok(full);
    }
    let compact = other.builder.used();
    let broad = full.builder.used();
    if other.lacks() == full.lacks() && broad.is_superset(&compact) {
        return Ok(full);
    }
    // Restore independent controls from the wider expansion if they can
    // coexist with the compact branch selection. Check both views,
    // the existing inputs and the full object limits on each attempt.
    let restore: Vec<_> = broad.intersection(&other.held).cloned().collect();
    let chosen = restore_controls(other, restore);
    // A different combination of editable switches is not a superset.
    // When the two sets conflict, expand from the original controls.
    if full.lacks() == chosen.lacks() {
        let used = chosen.builder.used();
        if used.is_superset(&broad) && keeps_views(&full.builder, &chosen.builder) && keeps_view_controls(&full.builder, &chosen.builder) {
            return Ok(chosen);
        }
        let missing: Vec<_> = used.intersection(&full.held).cloned().collect();
        return Ok(restore_controls(full, missing));
    }
    Ok(chosen)
}

/// A whole set of switches can put a part back on the expensive path where
/// a dimension was baked in. Try its independent subsets. Every accepted
/// expansion keeps the inputs that worked before and fits the final model.
fn expand(run: Run, mut found: Found, names: Vec<String>) -> Found {
    if names.is_empty() {
        return found;
    }
    let mut groups = std::collections::VecDeque::from([names]);
    let mut left = found.builder.limit.saturating_mul(2);
    for _ in 0..TRIES {
        let Some(mut group) = groups.pop_front() else { break };
        let released = group.iter().cloned().collect();
        let held = found.held.difference(&released).cloned().collect();
        let Ok(next) = run(held) else { break };
        left = left.saturating_sub(next.builder.steps);
        if next.lacks() <= found.lacks()
            && next.held.is_subset(&found.held)
            // Activating a branch that reads uninitialised dimensions would
            // silently substitute zero for part of its shape.
            && next.builder.unset.borrow().is_subset(&found.builder.unset.borrow())
            && !exceeds_model(&next.builder)
            && preserves(&found.builder, &next.builder, &released)
        {
            found = next;
        } else if group.len() > 1 {
            let tail = group.split_off(group.len() / 2);
            groups.extend([group, tail]);
        } else if let Some(shape) = &next.builder.shape
            && shape.spare.get()
            && next.held.is_subset(&found.held)
            && next.builder.unset.borrow().is_subset(&found.builder.unset.borrow())
        {
            if next.attempt.stopped == [false; 2] && next.builder.data["forms"].as_array().is_some_and(|forms| forms.len() > MAX_FORMS) {
                shape.oversized.set(Some(next.held));
            } else if next.builder.require_both && next.attempt.stopped[0] && next.builder.size > super::MAX_DEFINITION {
                // A duplicated mesh can spend the byte budget before the preview
                // even reaches its plan. The one full replay has its own limits
                // and must still preserve every control and both views.
                shape.oversized.set(shape.oversized.take().or(Some(next.held)));
            }
        }
        if left == 0 {
            break;
        }
    }
    found.builder.evidence.pending(groups.into_iter().flatten());
    found
}

/// Use at most one final evaluation for a plan that could not fit
/// during selection. Keep the winning inputs, including the pens chosen
/// in a later pass, and discard any result that loses a working binding.
pub(super) fn retry_plan(run: Run, found: Found, tried: &BTreeSet<String>) -> Found {
    if found.attempt.stopped.contains(&true) || !found.builder.is_empty("forms") || found.held.is_subset(tried) {
        return found;
    }
    let held = found.held.intersection(tried).cloned().collect();
    if let Ok(next) = run(held)
        && next.held.is_subset(&found.held)
        && complete_replay(&found, &next)
        && !smaller(&found.builder, &next.builder)
        && !next.builder.used().is_disjoint(&found.held)
    {
        next
    } else {
        found
    }
}

pub(super) fn complete_replay(candidate: &Found, actual: &Found) -> bool {
    !actual.attempt.stopped.contains(&true)
        && !exceeds_model(&actual.builder)
        && keeps_views(&candidate.builder, &actual.builder)
        && keeps_view_controls(&candidate.builder, &actual.builder)
        && actual.builder.unset.borrow().is_subset(&candidate.builder.unset.borrow())
}

fn keeps_views(before: &Builder, after: &Builder) -> bool {
    let labels = |b: &Builder| b.data["symbols"].as_array().into_iter().flatten().any(|m| !m["text"].is_null());
    ["forms", "symbols"].into_iter().all(|k| before.is_empty(k) || !after.is_empty(k))
        && (!labels(before) || labels(after))
        && keeps_plan(before, after)
}

/// PROJECT2 can turn a fixed answer into a condition when a switch is
/// released. The switch must still control that projection, even if another
/// mark happens to read it too. Resolve each pass's own local formulas.
pub(super) fn keeps_plan(before: &Builder, after: &Builder) -> bool {
    use serde_json::Value;
    let controls = |b: &Builder, value: &Value, inputs: &std::cell::OnceCell<BTreeSet<String>>| {
        let mut formulas = Vec::new();
        super::texts(value, &mut formulas);
        let mut read = b.shared.reads(formulas);
        if !read.is_empty() {
            let names = inputs.get_or_init(|| b.inputs(|_| true).into_iter().collect());
            read.retain(|name| names.contains(name));
        }
        read
    };
    let (prior, next) = (std::cell::OnceCell::new(), std::cell::OnceCell::new());
    let keeps = |old: &Value, new: &Value| {
        let required = controls(before, old, &prior);
        required.is_empty() || required.is_subset(&controls(after, new, &next))
    };
    let (old, new) = (&before.data["plan_forms"], &after.data["plan_forms"]);
    if old.is_string() {
        if !new.is_string() || !keeps(old, new) {
            return false;
        }
    } else if !old.is_null() && old != new && !new.is_string() {
        return false;
    }

    // HOTSPOT2 is written only after selection. Count neither rejected
    // expressions nor duplicate IDs. Compare the output under each pass's
    // actual byte and parameter budgets without reserving drawing inputs.
    if before.plan_points.is_empty() && before.projected_points.is_empty() {
        return true;
    }
    let old = before.retained_plan_points();
    if old.is_empty() {
        return true;
    }
    let new = after.retained_plan_points();
    let ids: std::collections::BTreeMap<_, _> = new.iter().filter_map(|p| Some((p["source_id"].as_u64()?, p))).collect();
    let mut plain = new.iter().filter(|p| p["source_id"].is_null());
    old.iter().all(|point| {
        // A newly released switch can insert anonymous alternatives
        // before a former snap. Match an ordered subsequence, never
        // reusing a point or substituting one explicit ID for another.
        match point["source_id"].as_u64() {
            Some(id) => ids.get(&id).is_some_and(|p| keeps(point, p)),
            None => plain.any(|p| keeps(point, p)),
        }
    })
}

/// The part `names` are the inputs of, with as many of them as let both scripts run to their end, and then `pens` in the room they
/// leave. `like` are the inputs held in the same part with other values, which do as well here if they do at all.
pub(super) fn search(run: Run, names: &[String], pens: &[String], like: Option<&BTreeSet<String>>) -> Result<Found> {
    if let Some(like) = like {
        let found = run(like.clone())?;
        if found.attempt.stopped == [false; 2] && !exceeds_model(&found.builder) {
            return Ok(found);
        }
    }
    let late = names.get(FEW..).unwrap_or_default();
    let mut found = narrow(run, late.iter().chain(pens).cloned().collect())?;
    if late.is_empty() {
        return inked(run, found, pens);
    }
    let group: BTreeSet<_> = late.iter().map(String::as_str).collect();
    let mut measurements = BTreeSet::new();
    let spare = found.builder.shape.as_ref().is_some_and(|shape| shape.spare.get());
    let mut switches = BTreeSet::new();
    let mut visible = BTreeSet::new();
    let mut needed = BTreeSet::new();
    let mut blocked = false;
    let rejected = |next: &Found, needs: &[String]| {
        if next.attempt.stopped.contains(&true) {
            let b = &next.builder;
            // If one script stopped before drawing anything, the other
            // can still show which measurements are independent of it.
            if measurements.is_empty() && b.is_empty("forms") != b.is_empty("symbols") {
                visible = b.used();
            }
            blocked |= needs.iter().any(|name| !group.contains(name.as_str()));
            needed.extend(requested(b).into_iter().filter(|name| group.contains(name.as_str())));
            for p in b.data["parameters"].as_array().into_iter().flatten() {
                if let Some(name) = p["name"].as_str().filter(|name| group.contains(name)) {
                    if matches!(p["kind"].as_str(), Some("length" | "angle" | "number")) {
                        measurements.insert(name.to_owned());
                    } else if spare && matches!(p["kind"].as_str(), Some("integer" | "yesno")) {
                        switches.insert(name.to_owned());
                    }
                }
            }
        }
    };
    found = give_back(&mut |held| Ok((run(held.clone())?, true)), found, late.to_vec(), TRIES, rejected)?;
    found = inked(run, found, pens)?;
    if spare && let Some(shape) = &found.builder.shape {
        // A compact preview can encounter a different structural request.
        // A switch has to qualify in both searches, including their macros.
        let mut plan = shape.plan.borrow_mut();
        switches.retain(|name| !needed.contains(name) && plan.as_ref().is_none_or(|prior| prior.contains(name)));
        *plan = Some(switches);
    }
    // A switch from the first group can be the first cause of every stop. Splitting
    // the later group by name then traps unrelated dimensions beside loop counts.
    if blocked && found.attempt.stopped == [false; 2] {
        measurements.retain(|name| found.held.contains(name) && !needed.contains(name));
        found = recover(run, found, measurements, &visible);
    }
    Ok(found)
}

fn requested(b: &Builder) -> BTreeSet<String> {
    b.shared.reads(b.needs.borrow().iter().map(|need| need.formula.as_str()).collect())
}

/// Try quantities together. A stop can reveal another required value, e.g. a loop
/// inside a loop. Spend at most one previous run's steps on failures before stopping.
fn recover(run: Run, found: Found, mut measurements: BTreeSet<String>, visible: &BTreeSet<String>) -> Found {
    let mut spent = 0;
    let mut focused = false;
    let mut previous = BTreeSet::<String>::new();
    for _ in 0..PATIENCE {
        if measurements.is_empty() || spent >= found.builder.steps.max(1) {
            break;
        }
        let Ok(next) = run(found.held.difference(&measurements).cloned().collect()) else { break };
        if next.attempt.stopped == [false; 2] {
            if next.held.is_subset(&found.held)
                && (!focused || next.builder.unset.borrow().is_subset(&found.builder.unset.borrow()))
                && !exceeds_model(&next.builder)
                && preserves(&found.builder, &next.builder, &measurements)
            {
                return next;
            }
            break;
        }
        spent += next.builder.steps;
        let asked = requested(&next.builder);
        let known = measurements.len();
        // If two consecutive stops need different fields of the same group, keep
        // that group at its current values on this pass. Never freeze an existing control.
        let current: BTreeSet<_> = measurements.intersection(&asked).filter_map(|s| prefix(s).map(str::to_owned)).collect();
        measurements.retain(|name| !asked.contains(name) && !prefix(name).is_some_and(|p| previous.contains(p) && current.contains(p)));
        // A switch we already draw with can keep exposing more loop
        // counts. If there is no room for two more failures like this,
        // try just the measurements seen in the other view. The complete
        // object must still gain a control without losing any others.
        let left = found.builder.steps.saturating_sub(spent);
        if !focused
            && left > 0
            && left < next.builder.steps.saturating_mul(2)
            && !measurements.is_disjoint(visible)
            && !measurements.is_subset(visible)
        {
            let used = found.builder.used();
            if next.builder.structural().iter().any(|name| used.contains(name)) {
                measurements.retain(|name| visible.contains(name));
                focused = true;
            }
        }
        if measurements.len() == known {
            break;
        }
        previous = current;
    }
    found
}

fn prefix(name: &str) -> Option<&str> {
    let (group, _) = name.strip_prefix("Input_")?.split_once('_')?;
    (!group.is_empty()).then_some(group)
}

fn smaller(before: &Builder, after: &Builder) -> bool {
    let counts = |b: &Builder| {
        let [forms, symbols] = ["forms", "symbols"].map(|key| b.data[key].as_array().map_or(0, Vec::len));
        let labels = b.data["symbols"].as_array().into_iter().flatten().filter(|s| !s["text"].is_null()).count();
        [forms, symbols, labels]
    };
    counts(after).into_iter().zip(counts(before)).any(|(new, old)| new < old)
}

/// A speculative pass must keep both views, all previous controls and gain a real control.
fn preserves(before: &Builder, after: &Builder, released: &BTreeSet<String>) -> bool {
    if smaller(before, after) {
        return false;
    }
    !after.used().is_disjoint(released) && keeps_plan(before, after) && keeps_view_controls(before, after)
}

fn may_release(found: &Found, next: &Found) -> bool {
    next.lacks() <= found.lacks() && (!exceeds_model(&next.builder) && retains_controls(found, next) || exceeds_model(&found.builder))
}

/// A stopped prefix can still contain tentative geometry. Once a pair
/// of views finishes, keep its working dimensions even if another branch
/// would draw as many (or more) marks using only constants.
fn retains_controls(found: &Found, next: &Found) -> bool {
    let (a, b) = (&found.builder, &next.builder);
    if found.attempt.stopped.contains(&true) {
        return keeps_plan(a, b);
    }
    keeps_views(a, b) && keeps_view_controls(a, b)
}

/// With its pens let go, but for those that draw the least where the object would have too many inputs.
fn inked(run: Run, found: Found, pens: &[String]) -> Result<Found> {
    if pens.is_empty() || found.builder.is_empty("symbols") {
        return Ok(found);
    }
    let mut held: BTreeSet<_> = found.held.iter().filter(|name| !pens.contains(name)).cloned().collect();
    for _ in 0..2 {
        let next = run(held.clone())?;
        // A material, pattern or line type becomes a parameter only when the
        // definition is finished. Reserve it now so a pen can keep its source
        // number instead of dropping an attribute or overflowing the model.
        let read = next.builder.read();
        let used = next.builder.inputs(|key| read.contains(key));
        let attributes = next.builder.named.keys().chain(next.builder.lettering.inputs.keys()).filter(|key| read.contains(*key)).count();
        let over = (used.len() + attributes).saturating_sub(next.builder.input_limit);
        if over > 0 {
            let marked = next.builder.marked();
            let mut least: Vec<_> = used.into_iter().filter(|name| pens.contains(name)).collect();
            least.sort_by_key(|name| marked.get(name));
            held.extend(least.into_iter().take(over));
            continue;
        }
        if may_release(&found, &next) {
            return Ok(next);
        }
        break;
    }
    Ok(found)
}

/// Releasing a dimension can leave an outline without an edge. A script
/// that reaches its end by omitting the affected body can lose a working
/// finish or control. Split that group just as for a stopped script.
fn retains(found: &Found, next: &Found, retry: bool, group: &[String]) -> bool {
    let (before, after) = (&found.builder, &next.builder);
    if next.lacks() > found.lacks() || exceeds_model(after) && (retry || !exceeds_model(before)) {
        return false;
    }
    if retry {
        return after.unset.borrow().is_subset(&before.unset.borrow()) && preserves(before, after, &group.iter().cloned().collect());
    }
    (found.attempt.stopped.contains(&true) || !smaller(before, after) || after.unset.borrow().is_subset(&before.unset.borrow()))
        && retains_controls(found, next)
        || exceeds_model(before)
}

/// Give back those the scripts can go on without the value of, a group at a time. One that
/// stops them loses the inputs of the formula they stopped at, or is halved.
fn give_back(
    again: Again,
    mut found: Found,
    late: Vec<String>,
    tries: usize,
    mut rejected: impl FnMut(&Found, &[String]),
) -> Result<Found> {
    let mut groups = std::collections::VecDeque::from([late]);
    let (mut switches, mut deferred) = (Vec::new(), Vec::new());
    let mut guards = Vec::<String>::new();
    let mut pair: Option<[String; 2]> = None;
    let mut split = false;
    let mut retry = false;
    for _ in 0..tries {
        let mut group = match groups.pop_front() {
            Some(group) => group,
            None if !deferred.is_empty() && found.attempt.stopped == [false; 2] => {
                retry = true;
                std::mem::take(&mut deferred)
            }
            None if !retry && pair.is_some() && found.attempt.stopped == [false; 2] && host_cuts(&found.builder) == 0 => {
                // A late pair was requested together with an earlier,
                // already editable control. Either member can be enough
                // on its own. Use only the trials remaining in this search.
                retry = true;
                let Some([a, b]) = pair.take() else { break };
                split = true;
                groups.push_back(vec![a]);
                vec![b]
            }
            None if !retry && !guards.is_empty() && found.attempt.stopped == [false; 2] => {
                // A broad release can stop on an outer condition while counts
                // deeper in the script are still free. Once they are settled,
                // use at most one remaining trial on the guards. No splitting
                // or further attempts, and no loss of controls or lettering.
                guards.retain(|key| found.held.contains(key));
                if !guards.is_empty()
                    && host_cuts(&found.builder) == 0
                    && let Ok((next, _)) = again(&found.held.iter().filter(|name| !guards.contains(name)).cloned().collect())
                    && host_cuts(&next.builder) == 0
                    && retains(&found, &next, true, &guards)
                {
                    found = next;
                }
                break;
            }
            None => break,
        };
        let attempt = again(&found.held.iter().filter(|name| !group.contains(name)).cloned().collect());
        if split && attempt.is_err() {
            return Ok(found);
        }
        let (next, more) = attempt?;
        if (!split || host_cuts(&next.builder) == 0) && retains(&found, &next, retry, &group) {
            found = next;
            switches.clear();
            if !more {
                break;
            }
            continue;
        }
        let needs = next.builder.structural();
        rejected(&next, &needs);
        if !more {
            groups.push_front(group);
            break;
        }
        let known = group.len();
        if let Some(shape) = &next.builder.shape
            && (tries == ROUNDS || shape.spare.get())
            && needs.len() > 1
            && next.attempt.stopped[0] != next.attempt.stopped[1]
        {
            shape.remember_view(&found, &next, &needs);
        }
        if !retry && next.attempt.stopped.contains(&true) && group.iter().any(|name| needs.contains(name)) {
            // A guarded operation asks for its switches before dimensions.
            // If holding the switches still left a dimension to fix, revisit
            // that last group once the dimensions are known. Share the same
            // step and trial budgets, and accept only a strict improvement.
            let dimension = next.builder.data["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|p| p["kind"] == "length" && p["name"].as_str().is_some_and(|name| needs.iter().any(|key| key == name)));
            if dimension {
                if !switches.is_empty() {
                    deferred = std::mem::take(&mut switches);
                }
            } else {
                switches = group.iter().filter(|name| needs.contains(name)).cloned().collect();
                if tries == TRIES
                    && next.builder.shape.is_some()
                    && next.attempt.stopped == [true; 2]
                    && needs.len() > 2
                    && let [a, b] = switches.as_slice()
                {
                    pair = Some([a.clone(), b.clone()]);
                }
                if tries == ROUNDS && switches.len() > 1 {
                    // Revisit the first compound decision together with flags
                    // that guarded subsequent decisions, not their row counts.
                    if guards.is_empty() {
                        guards.clone_from(&switches);
                    } else {
                        for p in next.builder.data["parameters"].as_array().into_iter().flatten() {
                            if p["kind"] == "yesno"
                                && let Some(key) = p["name"].as_str()
                                && switches.iter().any(|name| name == key)
                            {
                                guards.push(key.to_owned());
                            }
                        }
                    }
                }
            }
        }
        group.retain(|name| !needs.contains(name));
        if group.len() < known {
            if !group.is_empty() {
                groups.push_front(group);
            }
        } else if known > 1 {
            let rest = group.split_off(known / 2);
            groups.extend([group, rest]);
        }
    }
    // These controls were still in the queue when the search ran out
    // of attempts or steps. Their value need not determine the topology.
    found.builder.evidence.pending(groups.into_iter().flatten().chain(deferred).chain(pair.into_iter().flatten()));
    Ok(found)
}

/// Run with these inputs held, and whether there is work left to do so again.
type Again<'a> = &'a mut dyn FnMut(&BTreeSet<String>) -> Result<(Found, bool)>;

/// A longer model can shift the local result numbers of the entire plan.
/// Match complete identifiers and only rename results proved equal in order.
fn renumber(text: &str, names: &std::collections::BTreeMap<&str, &str>) -> String {
    let end = |c: char| !c.is_alphanumeric() && c != '_';
    let mut out = String::with_capacity(text.len());
    for token in text.split_inclusive(end) {
        let word = token.trim_end_matches(end);
        out.push_str(names.get(word).copied().unwrap_or(word));
        out.push_str(&token[word.len()..]);
    }
    out
}

/// Longer local names can take an inlined operand past Shared::keep's
/// threshold. Only fold a complete parenthesized expression to a local
/// with that exact definition. Preserve both parentheses and all operators.
fn matching_local<'a>(formula: &str, answers: &'a std::collections::BTreeMap<String, String>) -> Option<&'a str> {
    if let Some(name) = answers.get(formula) {
        return Some(name);
    }
    answers.get(&fold_operands(formula, answers)?).map(String::as_str)
}

fn fold_operands(formula: &str, answers: &std::collections::BTreeMap<String, String>) -> Option<String> {
    if !formula.contains("Value_") || formula.contains(['"', '\'', '`']) {
        return None;
    }
    let mut folded = String::with_capacity(formula.len());
    let mut groups = Vec::new();
    for c in formula.chars() {
        match c {
            '(' => groups.push(Some(folded.len() + 1)),
            ',' => *groups.last_mut()? = None,
            ')' => {
                if let Some(start) = groups.pop()?
                    && folded[start..].contains("Value_")
                    && let Some(local) = answers.get(&folded[start..])
                {
                    folded.truncate(start);
                    folded.push_str(local);
                }
            }
            _ => {}
        }
        folded.push(c);
    }
    groups.is_empty().then_some(folded)
}

/// When the first count is not an existing control, holding it may draw
/// more bodies before the next, independent stop. Require an exact prefix
/// and an unchanged, independently drawn plan, without spending a new trial.
fn longer_model(found: &Found, next: &Found) -> bool {
    next.held.len() == found.held.len() + 1
        && next.held.is_superset(&found.held)
        && found.builder.data["forms"].as_array().is_some_and(|old| old.iter().all(|f| f.get("void").is_none() && f.get("group").is_none()))
        && found.builder.data["plan_forms"] == 0
        && extends(found, next)
}

fn groups(forms: &[serde_json::Value]) -> BTreeSet<&str> {
    forms
        .iter()
        .flat_map(|form| {
            form["group"].as_str().into_iter().chain(form["cut_groups"].as_array().into_iter().flatten().filter_map(|v| v.as_str()))
        })
        .collect()
}

/// Allow extra geometry only on the part of its parameter domain where
/// the source contour is defined. The ordinary loop pass, including all
/// its conditional bodies, must remain usable outside that domain.
pub(super) fn contour_extension(base: &Found, previous: &Found, mut next: Found) -> Option<Found> {
    let trial = next.builder.loop_cases.as_mut()?;
    let domains = std::mem::take(&mut trial.domains);
    if domains.is_empty() || trial.before_contour? != previous.builder.data["forms"].as_array()?.len() {
        return None;
    }
    let mut next = loop_extension(base, next)?;
    if next.held != previous.held || next.builder.data["parameters"] != previous.builder.data["parameters"] {
        return None;
    }
    let first = previous.builder.data["forms"].as_array()?.len();
    let b = &mut next.builder;
    let forms = b.data["forms"].as_array_mut()?;
    if forms.len() <= first {
        return None;
    }
    let (old, new) = forms.split_at_mut(first);
    if !groups(old).is_disjoint(&groups(new)) {
        return None;
    }
    let mut limits = domains.into_iter();
    let mut valid = b.shared.keep(limits.next()?).ok()?;
    for domain in limits {
        valid = b.shared.keep(format!("and({valid},{domain})")).ok()?;
    }
    for form in new {
        let size = form.to_string().len();
        let prior = form["visible"].as_str()?;
        form["visible"] = b.shared.keep(format!("and({valid},{prior})")).ok()?.into();
        b.size += form.to_string().len().saturating_sub(size);
    }
    if b.size > super::MAX_DEFINITION || !extends(previous, &next) {
        return None;
    }
    next.notes.push("additional model forms only for nondegenerate contours".into());
    Some(next)
}

/// Keep the entire old view outside the matching counts, and add only
/// independent bodies under those counts. The script remains partial
/// even if this one case reached its end.
pub(super) fn loop_extension(found: &Found, mut next: Found) -> Option<Found> {
    let trial = next.builder.loop_cases.take()?;
    if !trial.domains.is_empty() {
        return None;
    }
    let tests = trial.tests;
    if tests.is_empty() || found.held != next.held || next.builder.data["parameters"] != found.builder.data["parameters"] {
        return None;
    }
    next.attempt.stopped[0] = true;
    let first = found.builder.data["forms"].as_array()?.len();
    let b = &mut next.builder;
    if b.data["forms"].as_array()?.len() <= first {
        return None;
    }
    let projection = b.data["plan_forms"].as_str().map(str::to_owned);
    let (old, new) = b.data["forms"].as_array_mut()?.split_at_mut(first);
    if !groups(old).is_disjoint(&groups(new)) {
        return None;
    }
    let mut tests = tests.into_iter();
    let mut count = b.shared.keep(tests.next()?).ok()?;
    for condition in tests {
        let condition = b.shared.keep(condition).ok()?;
        count = b.shared.keep(format!("and({count},{condition})")).ok()?;
    }
    // Never let an additional body leak into a projection of the old
    // model. The projection switch itself must be unchanged (extends).
    if let Some(project) = projection {
        count = b.shared.keep(format!("and({count},not({project}))")).ok()?;
    }
    for form in new {
        let size = form.to_string().len();
        let test = match form.get("visible") {
            None => count.clone(),
            Some(prior) => b.shared.keep(format!("and({count},{})", prior.as_str()?)).ok()?,
        };
        form["visible"] = test.into();
        b.size += form.to_string().len().saturating_sub(size);
    }
    if b.size > super::MAX_DEFINITION {
        return None;
    }
    // A switch representing an unsupported addition must not be offered
    // as a way to make the rest of the object disappear. Keep its actual
    // source setting only if neither the old nor the new view used it,
    // including points and the host depth. Use the normal held-input path.
    if !trial.omitted.is_empty() {
        let mut extra = vec![next.attempt.depth.as_str()];
        for point in b.plan_points.iter().chain(&b.projected_points) {
            super::texts(point, &mut extra);
        }
        if !trial.omitted.is_disjoint(&b.used()) || !trial.omitted.is_disjoint(&b.shared.reads(extra)) {
            return None;
        }
        b.data["parameters"].as_array_mut()?.retain(|p| p["name"].as_str().is_none_or(|key| !trial.omitted.contains(key)));
        next.held.extend(trial.omitted);
    }
    // Test the final guards too. Even the visibility conditions added
    // above can spend the last bytes needed for a plan snap.
    if !extends(found, &next) {
        return None;
    }
    next.notes.extend(found.notes.iter().cloned());
    next.notes.push("additional model forms only for matching loop counts".into());
    Some(next)
}

fn extends(found: &Found, next: &Found) -> bool {
    use serde_json::Value;
    fn same(
        a: &Value,
        b: &Value,
        names: &std::collections::BTreeMap<&str, &str>,
        answers: &std::collections::BTreeMap<String, String>,
    ) -> bool {
        match (a, b) {
            (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b, names, answers)),
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(k, a)| b.get(k).is_some_and(|b| same(a, b, names, answers)))
            }
            (Value::String(a), Value::String(b)) if a.contains("Value_") => {
                let left = renumber(a, names);
                left == *b || (b.contains("Value_") && fold_operands(&left, answers).as_ref() == Some(b))
            }
            _ => a == b,
        }
    }
    let (a, b) = (&found.builder, &next.builder);
    let (Some(old), Some(new)) = (a.data["forms"].as_array(), b.data["forms"].as_array()) else { return false };
    if found.attempt.stopped != [true, false]
        || next.attempt.stopped != found.attempt.stopped
        || found.attempt.dialog != next.attempt.dialog
        || found.attempt.stored != next.attempt.stored
        || old.is_empty()
        || new.len() <= old.len()
        // Only scoped cutters are permitted. The caller also establishes
        // that no cutter on one side of the prefix can affect the other.
        || new.iter().any(|f| f["cuts"] == "host" || f.get("void").is_some()
            && f["cut_groups"].as_array().is_none_or(|ids| ids.is_empty() || ids.iter().any(|v| !v.is_string())))
        || new[old.len()..].iter().all(|f| f.get("void").is_some())
        || !(a.data["plan_forms"] == 0 || a.data["plan_forms"].is_string())
        || a.data["symbols"].as_array().is_none_or(|marks| marks.is_empty() || marks.iter().any(|m| !m["text"].is_null()))
        || !a.shared.measures.borrow().is_empty()
        || !b.shared.measures.borrow().is_empty()
        || a.size_sources != b.size_sources
        || a.plan_points.len() != b.plan_points.len()
        || a.projected_points.len() != b.projected_points.len()
        || !b.unset.borrow().is_subset(&a.unset.borrow())
        || exceeds_model(b)
        || !b.used().is_superset(&a.used())
    {
        return false;
    }
    let mut extra = vec![found.attempt.depth.as_str()];
    for p in a.plan_points.iter().chain(&a.projected_points) {
        super::texts(p, &mut extra);
    }
    let mut read = a.read();
    read.extend(a.shared.reads(extra));
    if !next.held.is_disjoint(&read) || a.named.iter().any(|(key, value)| read.contains(key) && b.named.get(key) != Some(value)) {
        return false;
    }
    let locals = a.shared.list.borrow();
    let answers = b.shared.names.borrow();
    let mut names = std::collections::BTreeMap::new();
    for (name, formula) in locals.iter().filter(|(name, _)| read.contains(name)) {
        let Some(other) = matching_local(&renumber(formula, &names), &answers) else { return false };
        names.insert(name.as_str(), other);
    }
    renumber(&found.attempt.depth, &names) == next.attempt.depth
        && old.iter().zip(new).all(|(x, y)| same(x, y, &names, &answers))
        && same(&a.data["plan_forms"], &b.data["plan_forms"], &names, &answers)
        && same(&a.data["symbols"], &b.data["symbols"], &names, &answers)
        && a.plan_points.iter().zip(&b.plan_points).all(|(x, y)| same(x, y, &names, &answers))
        && a.projected_points.iter().zip(&b.projected_points).all(|(x, y)| same(x, y, &names, &answers))
        && (a.plan_points.is_empty() && a.projected_points.is_empty() || {
            let old = a.retained_plan_points();
            let new = b.retained_plan_points();
            old.len() == new.len() && old.iter().zip(&new).all(|(x, y)| same(x, y, &names, &answers))
        })
}

/// Hold as few more inputs as let both scripts run to their end. Each round
/// adds those of one formula, and only a gain is kept.
fn narrow(run: Run, initial: BTreeSet<String>) -> Result<Found> {
    let first = run(initial.clone())?;
    // A lettering retry can add a preset. Compare requests, not just
    // the set of inputs ultimately held by the drawing.
    let first_cost = (first.held == initial).then(|| (first.lacks(), first.builder.steps));
    let start = if first_cost.is_some() { initial } else { first.held.clone() };
    let limit = first.builder.limit * 4;
    let spent = std::cell::Cell::new(first.builder.steps);
    let charge = |steps| {
        spent.set(spent.get() + steps);
        spent.get() < limit
    };
    let mut again = |held: &BTreeSet<String>| -> Result<_> {
        let next = run(held.clone())?;
        let more = charge(next.builder.steps);
        Ok((next, more))
    };
    let (mut needs, mut asked) = (first.builder.structural(), first.builder.switches());
    let (mut found, mut tried, mut more) = (first, start.clone(), true);
    let mut extra = BTreeSet::new();
    let mut spare_round = false;
    for round in 0..ROUNDS {
        if found.attempt.stopped == [false; 2] || needs.is_empty() || !more {
            spare_round = true;
            break;
        }
        tried.extend(needs);
        if round >= PATIENCE {
            extra.extend(asked.iter().filter(|name| !tried.contains(*name)).cloned());
            tried.extend(asked);
        }
        let (next, left) = again(&tried)?;
        (needs, asked, more) = (next.builder.structural(), next.builder.switches(), left);
        if next.lacks() < found.lacks() || round == 0 && longer_model(&found, &next) {
            found = next;
        }
    }
    // Let go of those that turned out not to matter.
    let mut added: Vec<_> = found.held.difference(&start).cloned().collect();
    if added.len() > ROUNDS / 2 {
        found = give_back(&mut again, found, std::mem::take(&mut added), ROUNDS, |_, _| {})?;
    } else if added.len() < 2 {
        added.clear();
    } else if more && !extra.is_empty() && found.attempt.stopped == [false; 2] {
        // A switch held along with a loop count can hide that loop. Giving
        // the count back first would leave its entire branch fixed. Probe
        // the extra switches together while keeping the direct requests.
        // Spend only the single attempts those extra names would have had.
        let (group, direct): (Vec<_>, Vec<_>) = added.into_iter().partition(|name| extra.contains(name));
        let tries = group.len();
        let mut retry = |held: &BTreeSet<String>| {
            let (next, left) = again(held)?;
            more = left;
            Ok((next, left))
        };
        found = give_back(&mut retry, found, group, tries, |_, _| {})?;
        added = direct;
    }
    for (index, name) in added.iter().enumerate() {
        if !more {
            found.builder.evidence.pending(added[index..].iter().cloned());
            break;
        }
        let mut fewer = found.held.clone();
        fewer.remove(name);
        // Releasing the last switch can return to the exact first request
        // in this search. A strictly worse view cannot win, even on size.
        // Account for the original work before considering any spare rounds.
        if fewer == start
            && let Some((lacks, steps)) = first_cost
            && lacks > found.lacks()
        {
            more = charge(steps);
            continue;
        }
        let (next, left) = again(&fewer)?;
        more = left;
        // Keeping an expansion that no longer fits would force the next
        // pass to bake every switch, including unrelated dimensions.
        if may_release(&found, &next) {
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
    // Only lend a round if its entire step allowance also went unused.
    if spare_round
        && spent.get() <= limit.saturating_sub(found.builder.limit)
        && let Some(shape) = &found.builder.shape
    {
        shape.spare.set(true);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn angular_row(settings: &str, count: i64, model: &str, trial: bool) -> Found {
        row_with_contour(settings, count, model, trial, false)
    }

    fn row_with_contour(settings: &str, count: i64, model: &str, trial: bool, contour: bool) -> Found {
        use crate::{Catalog, Entry, Part, source::Scripts};
        let part = Part { signature: "GSYM".into(), ..Part::default() };
        let entry = Entry { path: "Row.gsm".into(), part: Some(part), ..Entry::default() };
        let (catalog, loaded, mut scripts) = (Catalog::default(), gdl::Loaded::default(), Scripts::default());
        scripts.by_role.insert("VLSC".into(), settings.into());
        scripts.by_role.insert("3DSC".into(), format!("block 1,1,sides\n{model}"));
        scripts.by_role.insert("2DSC".into(), "line2 0,0,sides,1".into());
        let draft = || {
            let mut b = Builder::new();
            b.shared.on = true;
            b.input("Input_sides", "integer", json!(count)).unwrap();
            b.input("Input_mode", "integer", json!(1)).unwrap();
            b.vars.insert("sides".into(), "Input_sides".into());
            b.vars.insert("mode".into(), "Input_mode".into());
            if model.contains("accessory") {
                b.input("Input_accessory", "yesno", json!(false)).unwrap();
                b.vars.insert("accessory".into(), "Input_accessory".into());
            }
            b
        };
        let (mut builder, mut notes) = (draft(), Vec::new());
        if trial {
            let mut cases = gdl::lists::loop_cases(&catalog, &loaded, &entry, &scripts, &mut draft());
            cases.try_contours = contour;
            cases.inactive.insert("Input_accessory".into());
            builder.loop_cases = Some(Box::new(cases));
        }
        let attempt = gdl::translate(&catalog, &loaded, &entry, &scripts, &mut builder, &mut notes, false).unwrap();
        Found { builder, attempt, notes, held: BTreeSet::new() }
    }

    #[test]
    fn loop_extension_keeps_the_common_prefix_of_two_interrupted_turns() {
        let draw = |trial, extra: &str| {
            angular_row(
                "if mode=1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                &format!(
                    "for i=1 to sides
                         addx i*i
                         block 0.1,0.2,0.3
                         del 1
                     next i
                     if sin(mode*15)>0 then rotz 15
                     if sin(mode*31)>0 then rotz 31
                     if sin(mode*63)>0 then rotz 63
                     if sin(mode*127)>0 then rotz 127
                     if accessory then addx missing
                     {extra}
                     block 1,2,3
                     prism sides,1, 0,0, 1,0, 1,1, 0,1"
                ),
                trial,
            )
        };
        let first = draw(false, "");
        let retry = draw(true, "");
        assert!(retry.notes.iter().any(|note| note.ends_with("dynamic vertex count")), "{:?}", retry.notes);
        let kept = loop_extension(&first, retry).unwrap();
        assert_eq!(kept.attempt.stopped, [true, false]);
        assert!(kept.held.contains("Input_accessory"));
        assert!(kept.builder.data["parameters"].as_array().unwrap().iter().all(|p| p["name"] != "Input_accessory"));
        assert!(kept.builder.data["forms"].as_array().unwrap().len() > 5);
        // A switch controlling another visible body must remain editable.
        let extra = "addx accessory*0.25";
        assert!(loop_extension(&draw(false, extra), draw(true, extra)).is_none());
    }

    #[test]
    fn loop_extension_keeps_only_the_assumptions_of_the_retained_model() {
        // A replay of two different open cuts can reach a missing value
        // past the original stop. It must not change the retained prefix.
        let draw = |trial, before: &str| {
            angular_row(
                "if mode = 1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                &format!(
                    "for i=1 to sides
                         addx i*i
                         block 1,1,1
                         del 1
                     next i
                     {before}
                     if mode=1 then
                         cutpolya 4,0,0, 0.2,0.2,7, 0.4,0.2,7, 0.4,0.4,7, 0.2,0.4,7
                         cutpolya 4,0,0, 0.6,0.6,7, 0.8,0.6,7, 0.8,0.8,7, 0.6,0.8,7
                     else
                         cutplane
                     endif
                     addx missingafter
                     prism sides,1, 0,0, 1,0, 1,1, 0,1"
                ),
                trial,
            )
        };
        let retained = draw(true, "");
        assert!(retained.builder.unset.borrow().is_empty(), "{:?}", retained.notes);
        assert!(retained.notes.iter().any(|note| note.contains("conditional cutting plane")), "{:?}", retained.notes);
        assert!(loop_extension(&draw(false, ""), retained).is_some());
        let bad = "addx missingbefore";
        assert!(loop_extension(&draw(false, bad), draw(true, bad)).is_none());
    }

    fn triangle_row(trial: bool, contour: bool, offset: &str, tail: &str) -> Found {
        row_with_contour(
            "if mode=1 then\nvalues \"sides\" 1,3,4\nendif",
            4,
            &format!(
                r#"for i=1 to sides
                addx i*i
                block 1,1,1
                del 1
            next i
            h=initaddonscope("PolyOperations","","")
            preparefunction h,"CreateContainer","in",""
            preparefunction h,"CreateContainer","out",""
            preparefunction h,"SetSourceContainer","in",""
            preparefunction h,"SetDestinationContainer","out",""
            dim tri[][3],pend[],names[]
            put 0,0,4*mode,0,0,3*mode,0,0
            for j=1 to 4
                tri[j][1]=get(1)
                tri[j][2]=get(1)
                tri[j][3]=0
            next j
            pend[1]=4
            preparefunction h,"Store","item",4,1,tri,pend
            preparefunction h,"OffsetParams","",1,{offset}
            n=callfunction(h,"ResizeContour","item",names)
            closeaddonscope h
            block 8,9,1+n
            {tail}"#
            ),
            trial,
            contour,
        )
    }

    #[test]
    fn polygon_scope_triangle_preserves_both_resize_counts_before_a_common_stop() {
        let run = |trial, contour, tail: &str| triangle_row(trial, contour, "mode-2", tail);
        let stop = "prism sides,1, 0,0, 1,0, 1,1, 0,1";
        let initial = run(false, false, stop);
        let prior = loop_extension(&initial, run(true, false, stop)).unwrap();
        let added = run(true, true, stop);
        assert!(added.notes.iter().any(|note| note.ends_with("dynamic vertex count")), "{:?}", added.notes);
        let merged = contour_extension(&initial, &prior, added).unwrap();
        let before = prior.builder.data["forms"].as_array().unwrap();
        let after = merged.builder.data["forms"].as_array().unwrap();
        assert_eq!(&after[..before.len()], before.as_slice());
        assert_eq!(after.len(), before.len() + 2);
        // Only one arm reaching the later stop cannot justify a partial merge.
        let other = run(true, true, &format!("if n=1 then\n{stop}\nendif"));
        assert!(other.notes.iter().any(|note| note.ends_with("dynamic polygon resize count")), "{:?}", other.notes);
        assert!(contour_extension(&initial, &prior, other).is_none());
    }

    #[test]
    fn polygon_scope_inner_ring_retains_the_conditional_early_end() {
        let run = |trial, contour| {
            triangle_row(
                trial,
                contour,
                "1",
                r#"if sides=3 then
                edgeFlag=-1
            else
                edgeFlag=15
            endif
            prism_ 9,1, 0,0,15, 5,0,15, 5,5,15, 0,5,15, 0,0,-1, 1,1,15, 1,2,edgeFlag, 2,1,15, 1,1,-1"#,
            )
        };
        let base = run(false, false);
        let ordinary = loop_extension(&base, run(true, false)).unwrap();
        let added = run(true, true);
        assert_eq!(added.attempt.stopped, [false, false], "{:?}", added.notes);
        let extended = contour_extension(&base, &ordinary, added).unwrap();
        let forms = extended.builder.data["forms"].as_array().unwrap();
        let old = ordinary.builder.data["forms"].as_array().unwrap();
        assert_eq!(&forms[..old.len()], old.as_slice());
        let visible = forms.last().unwrap()["visible"].as_str().unwrap();
        assert!(
            visible.contains("not((Input_sides)=(3))")
                || extended.builder.shared.list.borrow().iter().any(|(_, formula)| formula.contains("not((Input_sides)=(3))")),
            "{visible}"
        );
    }

    #[test]
    fn polygon_scope_triangle_guards_only_the_extra_tail_of_a_counted_row() {
        let run = |trial, contour| triangle_row(trial, contour, "1", "");
        let initial = run(false, false);
        let first = run(true, false);
        assert!(first.builder.loop_cases.as_ref().unwrap().needs_contours, "{:?}", first.notes);
        let prior = loop_extension(&initial, first).unwrap();
        let added = run(true, true);
        assert_eq!(added.attempt.stopped, [false, false], "{:?}", added.notes);
        assert!(loop_extension(&initial, run(true, true)).is_none());
        let extended = contour_extension(&initial, &prior, added).unwrap();
        let prefix = prior.builder.data["forms"].as_array().unwrap();
        let all = extended.builder.data["forms"].as_array().unwrap();
        assert_eq!(all.len(), prefix.len() + 1);
        assert_eq!(&all[..prefix.len()], prefix.as_slice());
        assert_eq!(extended.builder.data["parameters"], prior.builder.data["parameters"]);
        let last = all.last().unwrap()["visible"].as_str().unwrap();
        assert!(extended.builder.shared.reads(vec![last]).contains("Input_mode"));
        assert!(extended.notes.iter().any(|note| note.ends_with("nondegenerate contours")));
    }

    #[test]
    fn loop_extension_keeps_the_prefix_and_tests_every_offered_count() {
        let draw = |trial| {
            angular_row(
                "if mode = 1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                "for i=1 to sides\naddx i*i\nblock 1,1,1\ndel 1\nnext i",
                trial,
            )
        };
        let initial = draw(false);
        assert_eq!(initial.builder.data["forms"].as_array().unwrap().len(), 1);
        let extended = loop_extension(&initial, draw(true)).unwrap();
        assert_eq!(extended.attempt.stopped, [true, false]);
        assert!(extended.notes.iter().any(|note| note.ends_with("dynamic loop bound")));
        assert_eq!(initial.builder.data["symbols"], extended.builder.data["symbols"]);
        let forms = extended.builder.data["forms"].as_array().unwrap();
        assert_eq!(forms.len(), 5);
        assert_eq!(forms[0], initial.builder.data["forms"][0]);
        let offered = "or(or((Input_sides)=(1),(Input_sides)=(3)),(Input_sides)=(4))";
        assert_eq!(forms[1]["visible"], offered);
        assert_eq!(forms[4]["visible"], format!("and({offered},(4)<=(Input_sides))"));
    }

    #[test]
    fn loop_extension_reserves_the_original_snaps_after_adding_visibility() {
        let draw = |trial| {
            let mut row = angular_row(
                "if mode = 1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                "for i=1 to sides\naddx i*i\nblock 1,1,1\ndel 1\nnext i",
                trial,
            );
            row.builder.plan_points.push(json!({"at": ["0", "0"]}));
            row
        };
        let original = draw(false);
        let mut retry = draw(true);
        let extended = loop_extension(&original, draw(true)).unwrap();
        let guards = extended.builder.size - retry.builder.size;
        assert!(guards > 0);
        retry.builder.size = crate::convert::MAX_DEFINITION - guards;
        assert_eq!(retry.builder.retained_plan_points().len(), 1);
        assert!(loop_extension(&original, retry).is_none());
    }

    #[test]
    fn loop_extension_keeps_only_reachable_coordinates_for_each_count() {
        let draw = |trial| {
            angular_row(
                "if mode = 1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                "for i=1 to sides
                if mode=1 then addx i*i
                if sides=4 then addy i*i
                if mode=1 then
                    if sides=4 then
                        block 1,1,1
                    else
                        block 2,1,1
                    endif
                endif
                if sides=4 then del 1
                if mode=1 then del 1
                next i",
                trial,
            )
        };
        let initial = draw(false);
        let retry = draw(true);
        assert_eq!(retry.attempt.stopped, [false, false], "{:?}", retry.notes);
        let extended = loop_extension(&initial, retry).unwrap();
        assert_eq!(initial.builder.data["parameters"], extended.builder.data["parameters"]);
        assert_eq!(initial.builder.data["symbols"], extended.builder.data["symbols"]);
        let forms = extended.builder.data["forms"].as_array().unwrap();
        assert_eq!(forms[0], initial.builder.data["forms"][0]);
        // Two stack choices pass through the first three steps. Only a
        // count of four can reach the last one. Mode remains independent.
        assert_eq!(forms.len(), 1 + 3 * 2 + 1);
        assert!(forms[1..].iter().all(|f| f["visible"].is_string()));
    }

    #[test]
    fn loop_extension_periodic_put_moves_the_open_skin_with_its_cut_and_keeps_the_plan() {
        let draw = |trial| {
            angular_row(
                "",
                2,
                "cutplane 1,0
                rotz 90
                for ix=0 to (int(4/sides)+1)*sides*2 step sides
                    put ix,0,mode
                    if mode=1 then
                        put ix+sides/4,1,0
                    endif
                    put ix+sides/2,1,0
                    put ix+sides,0,mode
                next ix
                addx -sides
                extrude nsp/3,0,0,sides,48,get(nsp)
                del 2
                cutend
                block 1,1,ix",
                trial,
            )
        };
        let initial = draw(false);
        let found = loop_extension(&initial, draw(true)).unwrap();
        assert_eq!(found.attempt.stopped, [true, false]);
        assert!(found.notes.iter().any(|n| n.ends_with("dynamic loop bound")));
        assert_eq!(found.builder.data["symbols"], initial.builder.data["symbols"]);
        let forms = found.builder.data["forms"].as_array().unwrap();
        assert_eq!(forms.len(), 4);
        assert_eq!(forms[0], initial.builder.data["forms"][0]);
        let mut lengths = Vec::new();
        for skin in &forms[1..3] {
            assert_eq!(skin["allow_surface"], true);
            lengths.push(skin["polyhedron"]["faces"].as_array().unwrap().len());
            assert!(forms[3]["cut_groups"].as_array().unwrap().contains(&skin["group"]));
            let inputs = |v: &serde_json::Value| found.builder.shared.reads(vec![v.as_str().unwrap()]);
            assert!(inputs(&skin["repeat"][0][0]).contains("Input_sides"));
            assert!(inputs(&skin["repeat"][0][2]).contains("Input_sides"));
            assert!(inputs(&skin["visible"]).contains("Input_mode"));
        }
        lengths.sort_unstable();
        // The skin has two triangles per consecutive pair, no connecting face or caps.
        assert_eq!(lengths, [4, 6]);
        assert!(!found.builder.read().contains("Loop_Counter"));
    }

    #[test]
    fn loop_extension_periodic_put_rejects_gaps_changing_sections_and_consumed_queues() {
        for (prefix, middle, last, mask) in [
            ("", "ix+1,1,0", "ix+sides+1", 48),
            ("", "ix+1,ix,0", "ix+sides", 48),
            ("", "2*ix+1,1,0", "ix+sides", 48),
            ("", "ix+1,1,0", "ix+sides", 49),
            ("", "ix+1,1,-1", "ix+sides", 48),
            ("put 1,0,0", "ix+1,1,0", "ix+sides", 48),
            ("", "get(1),1,0", "ix+sides", 48),
        ] {
            let script = format!(
                "{prefix}\nfor ix=0 to 10 step sides\nput ix,0,0\nput {middle}\nput {last},0,0\nnext ix\naddx 0\nextrude nsp/3,0,0,1,{mask},get(nsp)"
            );
            let draw = |trial| angular_row("", 2, &script, trial);
            assert!(loop_extension(&draw(false), draw(true)).is_none(), "{script}");
        }
    }

    #[test]
    fn loop_extension_pops_the_active_count_and_the_extra_rotation() {
        let draw = |trial| {
            angular_row(
                "if mode=1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                "addx 0.125
                if mode=1 then rotz 15
                for i=1 to sides
                    if mode=1 then rotz 30
                next i
                if mode=1 then del sides+1
                block 1,2,3
                del 1
                block 2,3,4",
                trial,
            )
        };
        let initial = draw(false);
        let retry = draw(true);
        assert_eq!(retry.attempt.stopped, [false, false], "{:?}", retry.notes);
        assert!(!retry.notes.iter().any(|note| note.contains("more axes deleted")));
        let expected = angular_row("", 4, "addx 0.125\nblock 1,2,3\ndel 1\nblock 2,3,4", false);
        assert_eq!(retry.builder.data["forms"], expected.builder.data["forms"]);
        let extended = loop_extension(&initial, retry).unwrap();
        assert_eq!(extended.builder.data["parameters"], initial.builder.data["parameters"]);
        assert_eq!(extended.builder.data["symbols"], initial.builder.data["symbols"]);
        for form in &extended.builder.data["forms"].as_array().unwrap()[1..] {
            assert_eq!(form["visible"], "or(or((Input_sides)=(1),(Input_sides)=(3)),(Input_sides)=(4))");
        }
    }

    #[test]
    fn loop_extension_preserves_unknown_pops_and_reports_a_real_underflow() {
        let draw = |tail| {
            angular_row(
                "if mode=1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                &format!("for i=1 to sides\naddx 1\nnext i\n{tail}\nblock 1,2,3"),
                true,
            )
        };
        for tail in ["del sides+mode", "sides=mode\ndel sides+1", "del sides+0.25"] {
            let retry = draw(tail);
            assert!(retry.notes.iter().any(|note| note.ends_with("dynamic stack depth")), "{tail}: {:?}", retry.notes);
            assert_eq!(retry.builder.data["forms"].as_array().unwrap().len(), 1);
        }
        let short = draw("del 1+sides");
        assert!(short.notes.iter().any(|note| note.contains("more axes deleted")), "{:?}", short.notes);
    }

    #[test]
    fn loop_extension_uses_the_reachable_turn_under_a_shifted_threshold() {
        let draw = |trial| {
            angular_row(
                "if mode=1 then\nvalues \"sides\" 1,3,4\nendif",
                4,
                "for i=1 to sides
                    addx i*i
                    block 0.1,0.2,0.3
                    del 1
                next i
                if mode-2>1 then rotz 15
                if mode-2<1 then rotz 30
                if mode<=2 then block 1,2,3",
                trial,
            )
        };
        let initial = draw(false);
        let retry = draw(true);
        assert_eq!(initial.attempt.stopped, [true, false], "{:?}", initial.notes);
        assert_eq!(retry.attempt.stopped, [false, false], "{:?}", retry.notes);
        let extended = loop_extension(&initial, retry).unwrap();
        let forms = extended.builder.data["forms"].as_array().unwrap();
        assert_eq!(forms.len(), 6);
        let fixed = angular_row("", 4, "rotz 30\nblock 1,2,3", false);
        let mut body = forms[5].clone();
        assert!(body.as_object_mut().unwrap().remove("visible").is_some());
        assert_eq!(body, fixed.builder.data["forms"][1]);
        assert_eq!(extended.builder.data["parameters"], initial.builder.data["parameters"]);
    }

    #[test]
    fn loop_extension_excludes_projected_views_and_rejects_a_changed_projection() {
        let draw = |trial, projection: &str| {
            let mut item = angular_row("", 3, "for i=1 to sides\naddx i*i\nblock 1,1,1\ndel 1\nnext i", trial);
            item.builder.data["plan_forms"] = json!(projection);
            item
        };
        let initial = draw(false, "Input_mode");
        let more = loop_extension(&initial, draw(true, "Input_mode")).unwrap();
        assert_eq!(initial.builder.data["forms"][0], more.builder.data["forms"][0]);
        for form in &more.builder.data["forms"].as_array().unwrap()[1..] {
            assert!(form["visible"].as_str().unwrap().ends_with(",not(Input_mode))"));
        }
        assert!(loop_extension(&initial, draw(true, "not(Input_mode)")).is_none());
    }

    #[test]
    fn loop_extension_checks_the_actual_rounded_expression_and_preserves_a_later_stop() {
        let draw = |trial| {
            angular_row(
                "values \"sides\" range [4,)",
                24,
                "n=sides\nif mode=2 then n=8\nfor i=0 to int(n/2)\naddx i*i\nblock 1,1,1\ndel 1\nnext i\nmissing_command",
                trial,
            )
        };
        let initial = draw(false);
        let extended = loop_extension(&initial, draw(true)).unwrap();
        let forms = extended.builder.data["forms"].as_array().unwrap();
        assert_eq!(forms.len(), 14);
        assert_eq!(forms[0], initial.builder.data["forms"][0]);
        let test = forms[1]["visible"].as_str().unwrap();
        assert!(test.contains("rounddown") && test.contains("Input_sides") && test.contains("Input_mode"));
        assert!(test.contains(">=(12)") && test.contains("<(13)"));
        assert!(forms[1..].iter().all(|f| f["visible"] == test));
        assert!(extended.notes.iter().any(|note| note.contains("missing_command")));
    }

    #[test]
    fn loop_extension_rejects_a_crossing_cut_a_changed_view_and_unbounded_work() {
        let draw = |count, trial| angular_row("", count, "for i=1 to sides\naddx i*i\nblock 1,1,1\ndel 1\nnext i", trial);
        assert!(loop_extension(&draw(65, false), draw(65, true)).is_none());
        let mut initial = draw(4, false);
        let mut trial = draw(4, true);
        trial.builder.data["symbols"][0]["pen"] = json!(5);
        assert!(loop_extension(&initial, trial).is_none());
        let mut trial = draw(4, true);
        initial.builder.data["forms"][0]["group"] = json!("Prefix");
        trial.builder.data["forms"][0]["group"] = json!("Prefix");
        trial.builder.data["forms"][1] = json!({"void":true,"cuts":"forms","cut_groups":["Prefix"]});
        assert!(loop_extension(&initial, trial).is_none());
    }

    fn interrupted(held: BTreeSet<String>) -> Result<Found> {
        let mut builder = Builder::new();
        builder.shared.on = true;
        builder.input("Width", "length", json!(800))?;
        if held.is_empty() {
            builder.input("Steps", "integer", json!(6))?;
            builder.need("Steps");
        } else {
            builder.shared.named("Width / 3".into(), 0)?;
        }
        let half = builder.shared.named("Width / 2".into(), 0)?;
        let corner = builder.shared.named(format!("({half})+10"), 0)?;
        builder.data["forms"] = json!([{"to":"Width"}]);
        if !held.is_empty() {
            builder.data["forms"].as_array_mut().unwrap().push(json!({"to":half}));
        }
        builder.data["plan_forms"] = json!(0);
        builder.data["symbols"] = json!([{"line":[["0","0"],[corner,"Width"]]}]);
        builder.plan_points.push(json!({"x":half,"y":"Width"}));
        Ok(Found {
            builder,
            attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [true, false] },
            notes: vec![if held.is_empty() { "dynamic loop bound" } else { "dynamic vertex count" }.into()],
            held,
        })
    }

    #[test]
    fn branch_search_interrupted_model_keeps_a_proven_prefix_and_the_real_stop() {
        let runs = std::cell::Cell::new(0);
        let result = narrow(
            &|held| {
                runs.set(runs.get() + 1);
                interrupted(held)
            },
            BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(runs.get(), 2);
        assert!(result.held.contains("Steps"));
        assert_eq!(result.builder.data["forms"].as_array().unwrap().len(), 2);
        assert_eq!(result.builder.used(), BTreeSet::from(["Width".into()]));
        assert_eq!(result.attempt.stopped, [true, false]);
        assert_eq!(result.notes, ["dynamic vertex count"]);
    }

    #[test]
    fn branch_search_interrupted_model_proves_only_identical_extracted_operands() {
        let mut first = interrupted(BTreeSet::new()).unwrap();
        let mut next = interrupted(BTreeSet::from(["Steps".into()])).unwrap();
        let corner = |b: &Builder, extra: bool, op: &str| {
            if extra {
                for i in 1..=6 {
                    b.shared.named(format!("Width + {i}"), 0).unwrap();
                }
            }
            let value = b.shared.named("Width / 7".into(), 0).unwrap();
            // 159 bytes with one-digit local numbers, 175 with two.
            let part = b.shared.keep(vec![format!("({value})"); 16].join("+")).unwrap();
            assert_eq!(part.starts_with("Value_"), extra);
            b.shared.named(format!("(Width){op}({part})"), 0).unwrap()
        };
        first.builder.data["symbols"][0]["line"][1][0] = json!(corner(&first.builder, false, "-"));
        next.builder.data["symbols"][0]["line"][1][0] = json!(corner(&next.builder, true, "-"));
        assert!(longer_model(&first, &next));
        next.builder.data["symbols"][0]["line"][1][0] = json!(corner(&next.builder, true, "+"));
        assert!(!longer_model(&first, &next));
        // The extra level can be in the mark itself, outside a named formula.
        let plain = |b: &Builder, extra: bool, op| b.shared.formula(&corner(b, extra, op)).unwrap();
        first.builder.data["symbols"][0]["line"][1][0] = json!(plain(&first.builder, false, "-"));
        next.builder.data["symbols"][0]["line"][1][0] = json!(plain(&next.builder, true, "-"));
        assert!(longer_model(&first, &next));
        next.builder.data["symbols"][0]["line"][1][0] = json!(plain(&next.builder, true, "+"));
        assert!(!longer_model(&first, &next));
    }

    #[test]
    fn branch_search_interrupted_model_refuses_changed_controls_and_shifted_plan_formulas() {
        let mut first = interrupted(BTreeSet::new()).unwrap();
        let later = || interrupted(BTreeSet::from(["Steps".into()])).unwrap();
        let mut next = later();
        next.builder.data["symbols"][0]["line"][1][0] = json!("Value_2");
        assert!(!longer_model(&first, &next));
        let mut next = later();
        next.builder.plan_points[0]["x"] = json!("Value_1");
        assert!(!longer_model(&first, &next));
        let mut next = later();
        first.builder.projected_points.push(json!({"x":"cos(Width)", "y":"0"}));
        assert!(!longer_model(&first, &next));
        next.builder.projected_points.push(json!({"x":"sin(Width)", "y":"0"}));
        assert!(!longer_model(&first, &next));
        first.builder.projected_points.clear();
        let mut next = later();
        next.builder.data["forms"][0]["to"] = json!("Width + 1");
        assert!(!longer_model(&first, &next));
        let mut next = later();
        next.builder.data["forms"][1]["void"] = json!(true);
        assert!(!longer_model(&first, &next));
        let mut next = later();
        next.builder.data["forms"][1]["group"] = json!("trim");
        next.builder.data["forms"].as_array_mut().unwrap().push(json!({"void":true}));
        assert!(!longer_model(&first, &next));
        next.builder.data["forms"][2]["cut_groups"] = json!(["trim"]);
        assert!(longer_model(&first, &next));
        first.builder.data["forms"][0]["visible"] = json!("Steps");
        assert!(!longer_model(&first, &later()));
    }

    #[test]
    fn branch_search_retains_a_finish_when_releasing_offsets_would_lose_a_body() {
        let mut names = vec!["Finish".to_owned()];
        names.extend((1..FEW).map(|i| format!("Unused_{i}")));
        names.extend(["Offset".to_owned(), "Rise".to_owned()]);
        let run = |held: BTreeSet<String>| -> Result<Found> {
            let mut builder = Builder::new();
            builder.input("Finish", "integer", json!(1))?;
            for name in names[FEW..].iter().filter(|name| !held.contains(*name)) {
                builder.input(name, "length", json!(1))?;
            }
            let rise = if held.contains("Rise") { json!(1) } else { json!("Rise") };
            builder.data["forms"] = json!([{"to":rise}]);
            if held.contains("Offset") {
                builder.data["forms"].as_array_mut().unwrap().push(json!({"surface":"Finish"}));
            } else {
                // A missing conditional edge can hide the only body with this finish.
                builder.unset.borrow_mut().insert("outline.edge[1].length".into());
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let result = search(&run, &names, &[], None).unwrap();
        assert_eq!(result.builder.used(), BTreeSet::from(["Finish".to_owned(), "Rise".to_owned()]));
        assert!(result.builder.unset.borrow().is_empty());
    }

    #[test]
    fn branch_search_separates_requests_from_controls_still_queued_at_the_limit() {
        let names = (0..FEW + TRIES + 2).map(|i| format!("Input_row{i}")).collect::<Vec<_>>();
        let evidence = super::super::selection::Evidence::default();
        let run = |held: BTreeSet<String>| {
            let mut builder = Builder::new();
            builder.evidence = evidence.clone();
            let next = names[FEW..].iter().find(|name| !held.contains(*name));
            if let Some(key) = next {
                builder.input(key, "integer", json!(1))?;
                builder.need(key);
                evidence.stopped(&builder, 0);
            }
            evidence.attempt(1);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [next.is_some(), false] },
                notes: Vec::new(),
                held,
            })
        };
        let found = search(&run, &names, &[], None).unwrap();
        assert_eq!(found.attempt.stopped, [false; 2]);
        let report = evidence.report(&found.held);
        assert_eq!(report["attempts"], 1 + TRIES);
        assert_eq!(report["held"], TRIES + 2);
        assert_eq!(report["requested"], TRIES);
        assert_eq!(report["pending"], 2);
        assert_eq!(report["other"], 0);
        let mut released = found.held;
        released.remove(&names[FEW]);
        released.remove(names.last().unwrap());
        let report = evidence.report(&released);
        assert_eq!(report["requested"], TRIES - 1);
        assert_eq!(report["pending"], 1);
    }

    #[test]
    fn branch_search_revisits_switches_after_their_dimensions_are_fixed() {
        let names = ["Trim", "Offset", "Rise"].map(str::to_owned);
        for missing in [false, true] {
            let run = |held: BTreeSet<String>| -> Result<Found> {
                let mut builder = Builder::new();
                for name in names.iter().filter(|name| !held.contains(*name)) {
                    builder.input(name, if name == "Trim" { "integer" } else { "length" }, json!(1))?;
                }
                let stopped = !held.contains("Offset");
                if stopped {
                    // A conditional operation requests both the dimension it cannot
                    // evaluate and the outer switch. Holding the switch alone fails.
                    builder.need("Offset");
                    if !held.contains("Trim") {
                        builder.need("Trim");
                    }
                }
                let value = |name: &str| if held.contains(name) { json!(1) } else { json!(name) };
                builder.data["forms"] = json!([{"to":value("Rise"), "visible":value("Trim")}]);
                if missing && !held.contains("Trim") {
                    builder.unset.borrow_mut().insert("missing".into());
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                    notes: Vec::new(),
                    held,
                })
            };
            let first = run(names.iter().cloned().collect()).unwrap();
            let mut calls = 0;
            let mut again = |held: &BTreeSet<String>| {
                calls += 1;
                Ok((run(held.clone())?, true))
            };
            let result = give_back(&mut again, first, names.to_vec(), 4, |_, _| {}).unwrap();
            assert!(calls <= 4 && result.builder.unset.borrow().is_empty());
            assert!(result.held.contains("Offset") && !result.held.contains("Rise"));
            assert_eq!(result.held.contains("Trim"), missing);
        }
    }

    #[test]
    fn branch_search_revisits_outer_switches_before_releasing_inner_counts() {
        let earlier: Vec<_> = (0..PATIENCE).map(|i| format!("Stage{i}")).collect();
        let calls = std::cell::Cell::new(0);
        let run = |held: BTreeSet<String>| -> Result<Found> {
            calls.set(calls.get() + 1);
            let mut builder = Builder::new();
            for name in earlier.iter().map(String::as_str).chain(["Panels", "Facets", "Handle", "Width", "Diameter"]) {
                if !held.contains(name) {
                    builder.input(name, "integer", json!(1))?;
                }
            }
            let handle = !held.contains("Handle");
            let mut stopped = false;
            if let Some(stage) = earlier.iter().find(|k| !held.contains(*k)) {
                builder.need(stage);
                stopped = true;
            } else {
                if !held.contains("Panels") {
                    builder.need("Panels");
                    stopped = true;
                }
                // Holding the switch turns the handle off, so the script
                // no longer asks for its facet count until it is back on.
                if handle && !held.contains("Facets") {
                    builder.need("Facets");
                    builder.need("Handle");
                    stopped = true;
                }
            }
            builder.data["forms"] = json!([{"to":"Width"}]);
            if handle {
                builder.data["forms"].as_array_mut().unwrap().push(json!({"to":"Diameter", "visible":"Handle"}));
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: Vec::new(),
                held,
            })
        };
        let found = narrow(&run, BTreeSet::new()).unwrap();
        assert_eq!(found.attempt.stopped, [false; 2]);
        assert!(found.held.contains("Facets") && !found.held.contains("Handle"));
        assert_eq!(found.builder.used(), BTreeSet::from(["Diameter", "Handle", "Width"].map(str::to_owned)));
        assert!(calls.get() <= 1 + PATIENCE + 1 + PATIENCE + 3);
    }

    #[test]
    fn branch_search_retention_late_pair_keeps_earlier_control_and_rejects_bad_replays() {
        for fault in ["", "error", "missing", "cut"] {
            let shape = Structure::default();
            let draw = |held: BTreeSet<String>| -> Result<Found> {
                let mut builder = Builder::new();
                builder.shape = Some(shape.clone());
                for key in ["Depth", "Count", "Mode"] {
                    if !held.contains(key) {
                        builder.input(key, "integer", json!(1))?;
                    }
                }
                let stopped = !held.contains("Count");
                if stopped {
                    builder.need("Depth + Mode + Count");
                }
                let released = !held.contains("Mode") && !stopped;
                if released && fault == "error" {
                    return Err("invalid form".into());
                }
                builder.data["forms"] = if released { json!([{"visible":"Mode","to":"Depth"}]) } else { json!([{"to":"Depth"}]) };
                builder.data["symbols"] =
                    if released && fault == "missing" { json!([{"line":[]}]) } else { json!([{"text":{"value":"A"}}]) };
                if released && fault == "cut" {
                    builder.data["forms"][0]["cuts"] = json!("host");
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped; 2] },
                    notes: vec![],
                    held,
                })
            };
            let keys = ["Count", "Mode"].map(str::to_owned);
            let first = draw(BTreeSet::from(keys.clone())).unwrap();
            let mut calls = 0;
            let selected = give_back(
                &mut |held| {
                    calls += 1;
                    Ok((draw(held.clone())?, true))
                },
                first,
                keys.to_vec(),
                TRIES,
                |_, _| {},
            )
            .unwrap();
            assert!(calls <= 3);
            assert_eq!(selected.builder.used().contains("Mode"), fault.is_empty());
            assert!(selected.builder.used().contains("Depth"));
            assert!(selected.builder.data["symbols"][0]["text"].is_object());
        }
    }

    #[test]
    fn branch_search_retention_whole_view_rechecks_only_live_controls_in_a_spare_round() {
        for fault in ["", "spent", "cut", "text", "stop"] {
            let shape = Structure::default();
            shape.spare.set(fault != "spent");
            let draw = |held: BTreeSet<String>, preview: bool| -> Result<Found> {
                let mut builder = Builder::new();
                let released = !held.contains("Swing");
                for name in ["Swing", "Rail", "Count", "Depth"] {
                    if !held.contains(name) {
                        builder.input(name, "integer", json!(1))?;
                    }
                }
                builder.data["forms"] =
                    if released { json!([{"to":"Depth"},{"visible":"Swing"},{"visible":"Rail"}]) } else { json!([{"to":"Depth"}]) };
                if released && fault == "cut" {
                    builder.data["forms"][0]["cuts"] = json!("host");
                }
                builder.data["symbols"] =
                    if released && fault == "text" { json!([{"to":"Count"}]) } else { json!([{"text":{"value":"Tag"}}]) };
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt {
                        dialog: false,
                        depth: "0".into(),
                        stored: false,
                        stopped: [false, preview || released && fault == "stop"],
                    },
                    notes: vec![],
                    held,
                })
            };
            let first = draw(BTreeSet::from(["Swing", "Rail", "Count"].map(str::to_owned)), false).unwrap();
            let next = draw(BTreeSet::new(), true).unwrap();
            shape.remember_view(&first, &next, &["Count".to_owned()]);
            let called = std::cell::Cell::new(false);
            let selected = shape.recheck_view(
                &|held| {
                    called.set(true);
                    draw(held, false)
                },
                first,
            );
            assert_eq!(called.get(), fault != "spent");
            assert_eq!(selected.builder.used().contains("Rail"), fault.is_empty());
            assert!(selected.held.contains("Count"));
            assert!(selected.builder.used().contains("Depth"));
        }
    }

    #[test]
    fn branch_search_retention_replays_only_the_names_of_a_byte_limited_mesh() {
        for fault in ["", "other_stop", "missing_text", "spent"] {
            let shape = Structure::default();
            shape.spare.set(fault != "spent");
            let draw = |held: BTreeSet<String>, preview: bool| {
                let mut builder = Builder::new();
                builder.require_both = true;
                let interrupted = preview && !held.contains("Detail");
                if preview {
                    builder.shape = Some(shape.clone());
                }
                for name in ["Storage", "Detail"].into_iter().filter(|name| !held.contains(*name)) {
                    builder.input(name, "yesno", json!(true))?;
                    builder.data["forms"].as_array_mut().unwrap().push(json!({"visible":name,"to":10}));
                }
                if interrupted && fault != "other_stop" {
                    builder.size = super::super::MAX_DEFINITION + 1;
                }
                let label = !interrupted && (fault != "missing_text" || held.contains("Storage"));
                builder.data["symbols"] = if label { json!([{"text":{"value":"A"}}]) } else { json!([{"line":[] }]) };
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [interrupted; 2] },
                    notes: vec![],
                    held,
                })
            };
            let broad = draw(BTreeSet::from(["Detail".to_owned()]), true).unwrap();
            let _ = expand(&|held| draw(held, true), broad, vec!["Detail".to_owned()]);
            let compact = draw(BTreeSet::from(["Storage".to_owned()]), false).unwrap();
            let calls = std::cell::Cell::new(0);
            let selected = shape.recheck_row(
                &|held| {
                    calls.set(calls.get() + 1);
                    draw(held, false)
                },
                compact,
            );
            assert_eq!(calls.get(), usize::from(matches!(fault, "" | "missing_text")));
            assert_eq!(selected.builder.used().contains("Storage"), fault.is_empty());
            assert!(selected.builder.used().contains("Detail"));
            assert!(selected.builder.data["symbols"][0]["text"].is_object());
        }
    }

    #[test]
    fn branch_search_retention_retries_combined_guards_after_counts_without_losing_text() {
        for fault in ["", "text", "cut", "failed"] {
            let draw = |held: BTreeSet<String>| -> Result<Found> {
                let mut builder = Builder::new();
                for (key, kind) in [("Mode", "integer"), ("Base", "yesno"), ("Trim", "yesno"), ("Rows", "integer"), ("Count", "integer")] {
                    if !held.contains(key) {
                        builder.input(key, kind, json!(1))?;
                    }
                }
                let stopped = !held.contains("Count");
                if stopped {
                    builder.need(if !held.contains("Mode") {
                        "Mode + Base"
                    } else if !held.contains("Trim") {
                        "Trim + Rows"
                    } else {
                        "Count"
                    });
                }
                let released = !held.contains("Mode") && !held.contains("Base") && !held.contains("Trim");
                builder.data["forms"] = if released { json!([{"visible":"Mode + Base + Trim"}]) } else { json!([{"to":1}]) };
                builder.data["symbols"] = if released && fault == "text" { json!([{"line":[]}]) } else { json!([{"text":{"value":"A"}}]) };
                if released && !stopped && fault == "cut" {
                    builder.data["forms"][0]["cuts"] = json!("host");
                }
                if released && !stopped && fault == "failed" {
                    return Err("invalid form".into());
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                    notes: vec![],
                    held,
                })
            };
            let mut keys = ["Mode", "Base", "Trim", "Rows", "Count"].map(str::to_owned).to_vec();
            keys.extend((0..ROUNDS / 2).map(|i| format!("Extra_{i}")));
            let first = draw(keys.iter().cloned().collect()).unwrap();
            let mut calls = 0;
            let found = give_back(
                &mut |held| {
                    calls += 1;
                    Ok((draw(held.clone())?, true))
                },
                first,
                keys,
                ROUNDS,
                |_, _| {},
            )
            .unwrap();
            assert_eq!(calls, 5);
            assert_eq!(found.builder.used().len(), if fault.is_empty() { 3 } else { 0 });
            assert!(found.held.contains("Rows") && found.held.contains("Count"));
            assert!(found.builder.data["symbols"][0]["text"].is_object());
        }
    }

    #[test]
    fn branch_search_oversized_preview_rechecks_only_a_complete_choice_without_losing_controls() {
        let names = ["Detail", "Storage", "Count"].map(str::to_owned);
        for fault in ["", "control", "shorter", "unset", "oversized", "incomplete", "spent"] {
            let shape = Structure::default();
            shape.spare.set(fault != "spent");
            let controls = |held: BTreeSet<String>, preview: bool, fault: &str| {
                let mut builder = Builder::new();
                if preview {
                    builder.shape = Some(shape.clone());
                }
                for name in names.iter().filter(|name| !held.contains(*name)) {
                    builder.input(name, "integer", json!(1))?;
                }
                let count = if preview && !held.contains("Detail") || fault == "oversized" { MAX_FORMS + 1 } else { 2 };
                builder.data["forms"] = serde_json::Value::Array(vec![json!({"to": 1}); count]);
                if !held.contains("Storage") {
                    builder.data["forms"][0]["visible"] = json!("Storage");
                }
                if !held.contains("Detail") && fault != "control" {
                    builder.data["forms"][1]["visible"] = json!("Detail");
                }
                if fault == "unset" {
                    builder.unset.borrow_mut().insert("missing".into());
                }
                if fault != "shorter" {
                    builder.data["symbols"] = json!([{"line":[] }]);
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [fault == "incomplete", false] },
                    notes: vec![],
                    held,
                })
            };
            let held = BTreeSet::from(["Detail".to_owned(), "Count".to_owned()]);
            let broad = controls(held, true, "").unwrap();
            let kept = expand(&|held| controls(held, true, ""), broad, vec!["Detail".to_owned()]);
            assert!(kept.held.contains("Detail"));
            let compact = controls(BTreeSet::from(["Storage".to_owned()]), false, "").unwrap();
            let calls = std::cell::Cell::new(0);
            let selected = shape.recheck_row(
                &|held| {
                    calls.set(calls.get() + 1);
                    assert_eq!(held, BTreeSet::from(["Count".to_owned()]));
                    controls(held, false, fault)
                },
                compact,
            );
            assert_eq!(calls.get(), usize::from(fault != "spent"));
            assert!(selected.builder.used().contains("Detail"));
            assert_eq!(selected.builder.used().contains("Storage"), fault.is_empty(), "{fault}");
            assert!(!exceeds_model(&selected.builder));
            assert!(selected.builder.unset.borrow().is_empty());
        }
    }

    #[test]
    fn plan_switches_recheck_free_lengths_but_never_retry_the_requested_dimension() {
        let mut lengths = None;
        for needed in ["Input_depth", "Input_pitch"] {
            let mut builder = Builder::new();
            for name in ["Input_width", "Input_depth", "Input_pitch", "Height"] {
                builder.input(name, "length", json!(1)).unwrap();
            }
            builder.input("Input_divisions", "integer", json!(5)).unwrap();
            builder.need(needed);
            free_lengths(&mut lengths, &builder);
        }
        assert_eq!(lengths, Some(BTreeSet::from(["Input_width".to_owned()])));
    }

    #[test]
    fn plan_switches_follow_a_restored_cut_with_a_measurement_and_an_independent_contour() {
        let controls = ["Input_jamb", "Input_gap", "Input_line"].map(str::to_owned);
        for fault in ["", "lost", "unset", "changed", "spent"] {
            let calls = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>| {
                calls.set(calls.get() + 1);
                let mut builder = Builder::new();
                builder.data["forms"] = json!([{"cuts":"host","void":true}]);
                builder.data["symbols"] = json!([{"line":[]}]);
                for (i, name) in controls.iter().enumerate() {
                    if held.contains(name) {
                        continue;
                    }
                    builder.input(name, if i < 2 { "length" } else { "integer" }, json!(1))?;
                    match i {
                        0 => builder.data["forms"][0]["to"] = json!(name),
                        1 => {
                            builder.data["forms"][0]["from"] = json!(name);
                            if fault == "lost" {
                                builder.data["forms"][0]["to"] = json!(1);
                            } else if fault == "unset" {
                                builder.unset.borrow_mut().insert("missing".into());
                            }
                        }
                        _ => {
                            builder.data["symbols"][0]["visible"] = json!(name);
                            if fault == "changed" {
                                builder.data["forms"][0]["material"] = json!("Another");
                            }
                        }
                    }
                }
                builder.steps = if fault == "spent" { builder.limit } else { 2 };
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                    notes: vec![],
                    held,
                })
            };
            let first = run(BTreeSet::from(controls.clone())).unwrap();
            calls.set(0);
            let selected = restore_cut(&run, first, BTreeSet::from([controls[0].clone()]), BTreeSet::from([controls[1].clone()]), |_| {
                BTreeSet::from([controls[2].clone()])
            });
            let used = selected.builder.used();
            assert_eq!(calls.get(), if fault == "spent" { 1 } else { 3 });
            assert!(used.contains(&controls[0]));
            assert_eq!(used.contains(&controls[1]), matches!(fault, "" | "changed"), "{fault}");
            assert_eq!(used.contains(&controls[2]), !matches!(fault, "changed" | "spent"), "{fault}");
            assert!(selected.builder.unset.borrow().is_empty());
        }
    }

    #[test]
    fn plan_switches_reserve_only_unused_rounds_and_skip_requests_and_dimensions() {
        let mut names: Vec<_> = (0..FEW).map(|i| format!("Early_{i}")).collect();
        names.extend(["Input_count", "Input_contour", "Input_depth"].map(str::to_owned));
        for spare in [false, true] {
            let shape = Structure::default();
            let run = |held: BTreeSet<String>| {
                let mut builder = Builder::new();
                builder.shape = Some(shape.clone());
                if !spare {
                    builder.steps = builder.limit * 4;
                }
                for name in names.iter().skip(FEW).filter(|name| !held.contains(*name)) {
                    builder.input(name, if name == "Input_depth" { "length" } else { "integer" }, json!(1))?;
                }
                let stopped = held.len() < 3;
                if !held.contains("Input_count") {
                    builder.need("Input_count");
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                    notes: vec![],
                    held,
                })
            };
            search(&run, &names, &[], None).unwrap();
            assert_eq!(shape.spare.get(), spare);
            assert_eq!(shape.plan.take(), spare.then(|| BTreeSet::from(["Input_contour".to_owned()])));
        }
    }

    #[test]
    fn plan_switches_keep_every_cut_trial_and_reject_a_changed_host_formula() {
        let cuts: BTreeSet<_> = (0..=PATIENCE).map(|i| format!("Count_{i}")).collect();
        let switch = "Input_outline".to_owned();
        for (model, changed) in [(true, false), (true, true), (false, false)] {
            let calls = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>| {
                calls.set(calls.get() + 1);
                let mut builder = Builder::new();
                builder.shared.on = true;
                builder.input("Depth", "length", json!(5))?;
                let released = !held.contains(&switch);
                let depth = builder.shared.named(if released && changed { "Depth+1" } else { "Depth+2" }.into(), 0)?;
                builder.data["forms"] = json!([{"cuts":"host","void":true,"to":depth}]);
                builder.data["symbols"] = json!([{"line":[]}]);
                if released {
                    builder.input(&switch, "yesno", json!(true))?;
                    builder.data["symbols"][0]["visible"] = json!(switch);
                }
                let mut stopped = [false; 2];
                if let Some(name) = cuts.difference(&held).next() {
                    builder.input(name, "integer", json!(1))?;
                    builder.need(name);
                    stopped = [model, !model];
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped },
                    notes: vec![],
                    held,
                })
            };
            let mut held = cuts.clone();
            held.insert(switch.clone());
            let first = run(held).unwrap();
            calls.set(0);
            let result = restore_cut(&run, first, cuts.clone(), BTreeSet::new(), |_| {
                assert!(model);
                assert_eq!(calls.get(), PATIENCE);
                BTreeSet::from([switch.clone()])
            });
            assert_eq!(calls.get(), PATIENCE + usize::from(model));
            assert_eq!(result.builder.used().contains(&switch), model && !changed);
            assert!(result.builder.used().contains("Depth"));
        }
    }

    #[test]
    fn branch_search_restores_mesh_controls_without_baking_the_accessory() {
        let names = ["Detail", "Width", "Accessory"].map(str::to_owned);
        let run = |held: BTreeSet<String>, _probe: bool, _both: bool, shape: Option<Structure>| {
            let mut builder = Builder::new();
            for name in names.iter().filter(|n| !held.contains(*n)) {
                builder.input(name, "integer", json!(1))?;
            }
            let mut stopped = false;
            if !held.contains("Detail")
                && let Some(shape) = &shape
            {
                shape.record(&builder, "Detail");
                builder.need("Detail");
                stopped = true;
            }
            if !stopped {
                builder.data["forms"] = json!([{"to":"Width"}]);
                if !held.contains("Detail") {
                    builder.data["forms"][0]["visible"] = json!("Detail");
                }
                builder.data["symbols"] = json!([{"text":"{Accessory}"}]);
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: vec![],
                held,
            })
        };
        let found = solve(&run, &names, &[], None, false, &gdl::Loaded::default()).unwrap();
        assert_eq!(found.builder.used(), BTreeSet::from(names.clone()));
        assert!(found.held.is_empty());
        let placed = solve(
            &|held, probe, both, shape| {
                assert!(shape.is_none());
                run(held, probe, both, shape)
            },
            &names,
            &[],
            None,
            true,
            &gdl::Loaded::default(),
        )
        .unwrap();
        assert_eq!(found.builder.used(), placed.builder.used());
    }

    #[test]
    fn branch_search_probe_replays_when_the_limit_or_a_group_was_consulted_even_on_a_failed_trial() {
        for reason in ["unused", "limit", "cut", "spare", "ordinary"] {
            let shape = Structure::default();
            let probes = std::cell::Cell::new(0);
            let draw = |held: BTreeSet<String>, probe: bool, both: bool| {
                assert!(!both);
                let mut builder = Builder::new();
                builder.branch_probe = probe;
                if reason != "ordinary" {
                    builder.shape = Some(shape.clone());
                }
                builder.limit = 100;
                builder.steps = if reason == "spare" { 70 } else { 80 };
                probes.set(probes.get() + usize::from(probe));
                if held.is_empty() {
                    builder.input("Panels", "integer", json!(1))?;
                    builder.input("Trim", "integer", json!(1))?;
                    builder.need("Panels + Trim");
                    builder.data["forms"] = serde_json::Value::Array(vec![json!({"to":100}); BRANCH_FORMS + 1]);
                    if reason == "limit" {
                        assert_eq!(exceeds_model(&builder), probe);
                    }
                    if reason == "cut" {
                        assert_eq!(builder.testing_branches(), probe);
                    }
                } else {
                    builder.data["forms"] = json!([{"to":10}]);
                }
                let stopped = held.len() != 2;
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                    notes: vec!["kept".to_owned()],
                    held,
                })
            };
            let names = ["Panels", "Trim"].map(str::to_owned);
            let found = select(&draw, &names, &[], None).unwrap();
            assert_eq!(found.held, BTreeSet::from(names));
            assert_eq!(found.notes, ["kept"]);
            assert_eq!(probes.get(), if reason == "unused" { 0 } else { 4 }, "{reason}");
        }
    }

    #[test]
    fn branch_search_probe_preserves_both_boundaries_of_the_group_limit() {
        for probe in [false, true] {
            let mut builder = Builder::new();
            builder.branch_probe = probe;
            builder.shape = Some(Structure::default());
            assert!(!builder.too_many_forms(BRANCH_FORMS));
            assert!(builder.too_many_forms(MAX_FORMS + 1));
            assert!(!builder.shape.as_ref().unwrap().probe_used.get());
            assert_eq!(builder.too_many_forms(BRANCH_FORMS + 1), probe);
            assert_eq!(builder.too_many_forms(MAX_FORMS), probe);
            assert!(builder.shape.as_ref().unwrap().probe_used.get());
        }
    }

    #[test]
    fn branch_search_uses_the_entire_capacity_on_a_single_path_and_keeps_placement_choices() {
        let run = |held: BTreeSet<String>, probe: bool, require_both: bool| {
            assert!(!probe && !require_both);
            let mut builder = Builder::new();
            builder.data["forms"] = serde_json::Value::Array(vec![json!({"to":100}); BRANCH_FORMS + 1]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let result = select(&run, &[], &[], None).unwrap();
        assert_eq!(result.builder.data["forms"].as_array().unwrap().len(), BRANCH_FORMS + 1);
        let placement = BTreeSet::from(["Mode".to_owned()]);
        assert_eq!(select(&run, &[], &[], Some(&placement)).unwrap().held, placement);
    }

    #[test]
    fn branch_search_narrow_reuses_only_an_exact_losing_request_and_charges_its_steps() {
        for (preset, steps, spare) in [(false, 75, true), (false, 80, false), (true, 80, false)] {
            let shape = Structure::default();
            let calls = std::cell::Cell::new(0);
            let initial = BTreeSet::from(["HeldPen".to_owned(), "LateInput".to_owned()]);
            let run = |mut held: BTreeSet<String>| {
                calls.set(calls.get() + 1);
                let mut builder = Builder::new();
                builder.shape = Some(shape.clone());
                builder.limit = 100;
                builder.steps = steps;
                let stopped = held == initial;
                if stopped {
                    if preset {
                        held.insert("Preset".into());
                    }
                    for key in ["Handle", "Panels"] {
                        builder.input(key, "integer", json!(1))?;
                    }
                    builder.need("Handle + Panels");
                }
                builder.data["forms"] = json!([{"to":10}]);
                builder.data["symbols"] = json!([{"line":[[0,0],[1,1]]}]);
                let notes = held.iter().cloned().collect();
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                    notes,
                    held,
                })
            };
            let found = narrow(&run, initial.clone()).unwrap();
            let mut expected = initial.clone();
            expected.insert(if preset { "Preset" } else { "Panels" }.into());
            assert_eq!(found.held, expected);
            assert_eq!(found.notes, expected.into_iter().collect::<Vec<_>>());
            assert_eq!(calls.get(), if preset { 4 } else { 3 });
            assert_eq!(shape.spare.get(), spare);
        }
    }

    #[test]
    fn branch_search_keeps_a_fitting_variant_when_one_switch_exceeds_capacity() {
        let run = |held: BTreeSet<String>| {
            let mut builder = Builder::new();
            let stopped = held.is_empty();
            if stopped {
                for key in ["Large", "Trim"] {
                    builder.input(key, "integer", json!(1))?;
                }
                builder.need("Large + Trim");
            }
            if held.contains("Large") {
                builder.data["forms"] = json!([{"to":10}]);
            } else {
                builder.data["forms"] = serde_json::Value::Array(vec![json!({"to":100}); MAX_FORMS + 1]);
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: Vec::new(),
                held,
            })
        };
        let found = narrow(&run, BTreeSet::new()).unwrap();
        assert_eq!(found.held, BTreeSet::from(["Large".to_owned()]));
        assert!(!exceeds_model(&found.builder));
    }

    #[test]
    fn branch_search_placed_advancing_counts_must_keep_opening_controls_views_and_cuts() {
        let names = ["Width", "Swing", "Copies"].map(str::to_owned);
        for fault in ["", "control", "cut", "plan", "unset", "stopped", "shorter", "unused"] {
            let retries = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>, probe: bool, both: bool, counts: Option<Structure>| {
                let mut builder = Builder::new();
                builder.input("Width", "length", json!(900))?;
                builder.input("Swing", "angle", json!(45))?;
                let moving = !held.contains("Copies");
                if moving {
                    builder.input("Copies", "integer", json!(5))?;
                }
                let mut stopped = [false; 2];
                builder.data["forms"] = json!([{"to":"Width"},{"cuts":"host","void":true}]);
                builder.data["symbols"] = json!([{"line":"Swing"},{"line":"Width"}]);
                if moving && let Some(counts) = counts {
                    counts.record(&builder, "Copies");
                    builder.need("Copies");
                    stopped[0] = true;
                } else if moving {
                    assert!(both && !probe);
                    retries.set(retries.get() + 1);
                    if fault != "unused" {
                        builder.data["forms"][0]["repeat"] = json!([["Copies", 20, 0, 0]]);
                    }
                    match fault {
                        "control" => builder.data["symbols"][0]["line"] = json!(45),
                        "cut" => builder.data["forms"][1] = json!({"to":"Width"}),
                        "plan" => builder.data["symbols"] = json!([]),
                        "unset" => {
                            builder.unset.borrow_mut().insert("missing".into());
                        }
                        "stopped" => stopped[1] = true,
                        "shorter" => builder.data["symbols"] = json!([{"line":"Swing"}]),
                        _ => {}
                    }
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped },
                    notes: vec![],
                    held,
                })
            };
            let found = opening_counts(&run, &names, &[], None).unwrap();
            assert_eq!(retries.get(), 1);
            let used = found.builder.used();
            assert!(used.contains("Width") && used.contains("Swing"));
            assert_eq!(used.contains("Copies"), fault.is_empty(), "{fault}");
            assert_eq!(host_cuts(&found.builder), 1);
            assert_eq!(found.builder.data["symbols"].as_array().unwrap().len(), 2);
            assert!(found.builder.unset.borrow().is_empty());
        }
    }

    #[test]
    fn branch_search_placed_advancing_counts_can_still_use_an_array_when_fixed_copies_fail() {
        let run = |held: BTreeSet<String>, _, _, counts: Option<Structure>| {
            let mut builder = Builder::new();
            if !held.contains("Copies") {
                builder.input("Copies", "integer", json!(5))?;
            }
            let incomplete = counts.is_some();
            if let Some(counts) = counts {
                if !held.contains("Copies") {
                    counts.record(&builder, "Copies");
                    builder.need("Copies");
                }
            } else {
                builder.data["forms"] = json!([{"to":20,"repeat":[["Copies",0,25,0]]}]);
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [incomplete, false] },
                notes: vec![],
                held,
            })
        };
        let found = opening_counts(&run, &["Copies".into()], &[], None).unwrap();
        assert_eq!(found.attempt.stopped, [false; 2]);
        assert_eq!(found.builder.used(), BTreeSet::from(["Copies".to_owned()]));
    }

    #[test]
    fn branch_search_placed_advancing_counts_try_an_inherited_layout_before_deferring() {
        let like = BTreeSet::from(["Style".to_owned()]);
        for valid in [true, false] {
            let calls = std::cell::Cell::new(0);
            let run = |held, _, _, counts: Option<Structure>| {
                let first = calls.get() == 0;
                calls.set(calls.get() + 1);
                assert_eq!(counts.is_none(), first);
                if first {
                    assert_eq!(held, like);
                }
                let mut builder = Builder::new();
                builder.data["forms"] = json!([{"to": 1000}]);
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [first && !valid, false] },
                    notes: vec![],
                    held,
                })
            };
            let found = opening_counts(&run, &["Style".into()], &[], Some(&like)).unwrap();
            assert_eq!(found.attempt.stopped, [false; 2]);
            assert_eq!(calls.get(), if valid { 1 } else { 2 });
        }
    }

    #[test]
    fn branch_search_placed_advancing_counts_skip_replay_for_unrelated_placements() {
        let calls = std::cell::Cell::new(0);
        let run = |held, _, _, _| {
            calls.set(calls.get() + 1);
            let mut builder = Builder::new();
            builder.data["forms"] = json!([{"to": 1000}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: vec![],
                held,
            })
        };
        opening_counts(&run, &[], &[], None).unwrap();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn branch_search_placed_varying_prioritises_sizes_and_keeps_each_views_controls() {
        let changed = BTreeSet::from(["Width".to_owned(), "Input_count".to_owned()]);
        let draw = |held: BTreeSet<String>| -> Result<Found> {
            let mut builder = Builder::new();
            builder.input("Depth", "length", json!(150))?;
            let width = if held.contains("Width") {
                json!(900)
            } else {
                builder.input("Width", "length", json!(900))?;
                json!("Width")
            };
            let count = if held.contains("Input_count") {
                json!(2)
            } else {
                builder.input("Input_count", "integer", json!(2))?;
                json!("Input_count")
            };
            builder.steps = 10;
            builder.data["forms"] = json!([{"to":width, "from":"Depth","count":count},{"cuts":"host","void":true,"to":"Depth"}]);
            builder.data["symbols"] = json!([{"line":[[0,0],[width,"Depth"]]}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let whole = draw(BTreeSet::new()).unwrap().builder;
        for fault in 0..5 {
            let mut found = draw(changed.clone()).unwrap();
            let total = found.builder.limit;
            let run = |held: BTreeSet<String>, left| {
                assert!(!held.contains("Width"));
                assert_eq!(left, if held.is_empty() { total - 10 } else { total });
                let mut next = draw(held)?;
                if next.held.is_empty() {
                    match fault {
                        1 => next.builder.data["symbols"][0]["line"][1][1] = json!(150),
                        2 => next.builder.data["forms"][1] = json!({"to":"Depth"}),
                        3 => next.attempt.stopped[1] = true,
                        4 => next.builder.data["forms"][0]["to"] = json!(900),
                        _ => {}
                    }
                }
                Ok(next)
            };
            let recovered = varying_inputs(&run, &mut found, &whole, &changed, &crate::Part::default());
            assert!(recovered.contains("Width"));
            assert_eq!(recovered.contains("Input_count"), fault == 0);
            assert_eq!(found.held.contains("Input_count"), fault != 0);
        }
    }

    #[test]
    fn branch_search_placed_varying_retries_the_unseen_tail_after_a_structural_stop() {
        let changed = BTreeSet::from(["Input_pitch".to_owned(), "Input_span".to_owned(), "Input_spare".to_owned()]);
        let run = |held: BTreeSet<String>, left: usize| {
            let mut builder = Builder::new();
            builder.limit = left;
            builder.steps = 10;
            for name in changed.difference(&held) {
                builder.input(name, "length", json!(400))?;
            }
            let stopped = !held.contains("Input_pitch");
            let span = if held.contains("Input_span") { json!(400) } else { json!("Input_span") };
            if stopped {
                builder.need("Input_pitch / 1000");
                builder.data["forms"] = json!([{"to":"Input_pitch"}]);
            } else {
                builder.data["forms"] = json!([{"to":span}]);
                builder.data["symbols"] = json!([{"line":[[0,0],[span,0]]}]);
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let whole = run(BTreeSet::new(), 30).unwrap().builder;
        for limit in [20, 30] {
            let mut found = run(changed.clone(), limit).unwrap();
            let recovered = varying_inputs(&run, &mut found, &whole, &changed, &crate::Part::default());
            assert_eq!(recovered.contains("Input_span"), limit == 30);
            assert!(found.held.contains("Input_pitch") && found.held.contains("Input_spare"));
        }
    }

    #[test]
    fn branch_search_placed_varying_checks_leaf_angles_against_both_views_after_blocked_cuts() {
        let part = crate::Part { signature: "DSYM".into(), ..crate::Part::default() };
        let changed = BTreeSet::from(["Input_rake", "Input_depth", "Input_swing", "Input_arc"].map(str::to_owned));
        let angles = BTreeSet::from(["Input_swing", "Input_arc"].map(str::to_owned));
        let draw = |held: BTreeSet<String>, left: usize| -> Result<Found> {
            let mut builder = Builder::new();
            builder.limit = left;
            builder.steps = 10;
            builder.input("Width", "length", json!(850))?;
            for key in changed.difference(&held) {
                builder.input(key, if key == "Input_depth" { "length" } else { "angle" }, json!(35))?;
            }
            let blocked = ["Input_rake", "Input_depth"].into_iter().find(|key| !held.contains(*key));
            if let Some(key) = blocked {
                builder.need(key);
            }
            let at = |key: &str| if held.contains(key) { json!(35) } else { json!(key) };
            builder.data["forms"] = json!([{"angle":at("Input_swing"),"to":"Width"}]);
            builder.data["symbols"] = json!([{"angle":at("Input_arc"),"radius":"Width"}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [blocked.is_some(); 2] },
                notes: Vec::new(),
                held,
            })
        };
        let whole = draw(BTreeSet::new(), 30).unwrap().builder;
        for fault in 0..5 {
            let mut found = draw(changed.clone(), if fault == 1 { 29 } else { 30 }).unwrap();
            let run = |held: BTreeSet<String>, left| {
                assert!(left >= 10);
                let mut next = draw(held, left)?;
                if !next.attempt.stopped.contains(&true) {
                    assert_eq!(left, 10);
                    match fault {
                        2 => next.builder.data["forms"][0]["angle"] = json!("Input_swing + 1"),
                        3 => next.builder.data["symbols"][0]["angle"] = json!("Input_arc - 1"),
                        4 => next.builder.data["symbols"][0]["radius"] = json!(850),
                        _ => {}
                    }
                }
                Ok(next)
            };
            let recovered = varying_inputs(&run, &mut found, &whole, &changed, &part);
            if fault == 0 {
                assert_eq!(recovered, angles);
            } else {
                assert!(recovered.is_empty());
                assert_eq!(found.held, changed);
            }
        }
    }

    #[test]
    fn branch_search_placed_varying_counts_separate_an_unbounded_axis() {
        let changed = BTreeSet::from(["Input_rows".to_owned(), "Input_cols".to_owned()]);
        let run = |held: BTreeSet<String>, left: usize| {
            let mut builder = Builder::new();
            builder.limit = left;
            builder.steps = 10;
            for name in changed.difference(&held) {
                builder.input(name, "integer", json!(3))?;
            }
            let mut limits = crate::convert::InputLimits::default();
            limits.bounds.insert("Input_rows".to_owned(), (1., f64::INFINITY));
            builder.shared.use_limits(Some(limits.into()));
            let stopped = !held.contains("Input_cols");
            if stopped {
                builder.need("(Input_cols)+(Input_rows)");
            }
            let rows = if held.contains("Input_rows") { json!(3) } else { json!("Input_rows") };
            builder.data["forms"] = json!([{"to":rows}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let whole = run(BTreeSet::new(), 20).unwrap().builder;
        let mut found = run(changed.clone(), 20).unwrap();
        assert_eq!(varying_inputs(&run, &mut found, &whole, &changed, &crate::Part::default()), BTreeSet::from(["Input_rows".to_owned()]));
        assert_eq!(found.held, BTreeSet::from(["Input_cols".to_owned()]));
    }

    #[test]
    fn branch_search_placed_profile_replays_both_views_and_preserves_existing_rows() {
        let names = ["Input_web", "Input_flange"].map(str::to_owned);
        for fault in ["", "pitch", "control", "cut", "plan", "surface", "extra", "stopped", "range", "unused"] {
            let calls = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>, left: usize| {
                calls.set(calls.get() + 1);
                let mut builder = Builder::new();
                builder.limit = left;
                builder.steps = 10;
                builder.input("Input_rows", "integer", json!(3))?;
                builder.input("Input_rail", "length", json!(120))?;
                let mut limits = crate::convert::InputLimits::default();
                if held.contains("Input_flange") || fault != "range" {
                    limits.expressions.insert(("Input_rail".into(), "max_expr"));
                }
                builder.shared.use_limits(Some(limits.into()));
                let depth = if held.contains("Input_web") {
                    json!(18)
                } else {
                    builder.input("Input_web", "length", json!(18))?;
                    json!("Input_web")
                };
                builder.data["forms"] = json!([
                    {"from":0,"to":depth,"repeat":[["Input_rows",0,0,"Input_rail"]]},
                    {"cuts":"host","void":true,"from":0,"to":48}
                ]);
                builder.data["symbols"] = json!([{"line":[[0,0],["Input_rows","Input_rail"]]}]);
                let mut stopped = [false; 2];
                if !held.contains("Input_flange") {
                    builder.input("Input_flange", "length", json!(4))?;
                    let first = &mut builder.data["forms"][0];
                    first["from"] = json!("Input_flange-4");
                    first["allow_surface"] = json!(true);
                    match fault {
                        "pitch" => first["repeat"][0][3] = json!("Input_rail+1"),
                        "control" => first["repeat"][0][0] = json!(3),
                        "cut" => builder.data["forms"][1]["to"] = json!(47),
                        "plan" => builder.data["symbols"][0]["line"][0][0] = json!(1),
                        "surface" => first["from"] = json!(18),
                        "unused" => first["from"] = json!(0),
                        "extra" => builder.data["forms"].as_array_mut().unwrap().push(json!({"to":9})),
                        "stopped" => stopped[1] = true,
                        _ => {}
                    }
                }
                Ok(Found {
                    builder,
                    held,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped },
                    notes: vec![],
                })
            };
            let mut selected = run(BTreeSet::from(names.clone()), 40).unwrap();
            let recovered = row_profiles(&run, &mut selected, &crate::Part::default(), names.to_vec());
            // The initial drawing, one batch and only on failure two singles.
            assert_eq!(calls.get(), if fault.is_empty() { 2 } else { 4 }, "{fault}");
            assert!(recovered.contains("Input_web"));
            assert_eq!(recovered.contains("Input_flange"), fault.is_empty(), "{fault}");
            assert!(selected.builder.used().contains("Input_rows"));
            assert!(selected.builder.used().contains("Input_rail"));
            assert!(selected.builder.used().contains("Input_web"));
        }
    }

    #[test]
    fn branch_search_placed_sizes_only_add_inactive_host_cut_alternatives() {
        let part = crate::Part { signature: "DSYM".into(), ..Default::default() };
        for fault in ["", "active", "unknown", "none", "shift", "mark", "solid", "depth", "missing"] {
            let draw = |held: BTreeSet<String>| -> Result<Found> {
                let mut b = Builder::new();
                let live = held.is_empty();
                let span = if live {
                    b.input("Width", "length", json!(750))?;
                    json!("Width")
                } else {
                    json!(750)
                };
                let edge = |w: serde_json::Value| json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[w,0],[w,1900],[0,1900]],"from":0,"to":240});
                let mut hole = edge(span.clone());
                if fault == "none" {
                    hole["visible"] = json!("0");
                } else if live {
                    hole["visible"] = json!("Width <= 800");
                }
                b.data["forms"] = json!([hole,{"from":0,"to":span}]);
                b.data["symbols"] = json!([{"line":[[0,0],[span,0]]}]);
                if live {
                    let mut extra = edge(span);
                    extra["visible"] = json!("Width > 800");
                    match fault {
                        "active" => extra["visible"] = json!("1"),
                        "unknown" => extra["visible"] = json!("Unbound"),
                        "shift" => b.data["forms"][0]["profile"][1][0] = json!(752),
                        "mark" => b.data["symbols"][0]["line"][0][1] = json!(15),
                        "solid" => b.data["forms"][1]["from"] = json!(10),
                        "missing" => {
                            b.unset.borrow_mut().insert("missing".into());
                        }
                        _ => {}
                    }
                    b.data["forms"].as_array_mut().unwrap().push(extra);
                }
                let depth = if live && fault == "depth" { "0.1" } else { "0" };
                Ok(Found {
                    builder: b,
                    attempt: gdl::Attempt { dialog: false, depth: depth.into(), stored: false, stopped: [false; 2] },
                    notes: Vec::new(),
                    held,
                })
            };
            let fixed = draw(BTreeSet::from(["Width".into()])).unwrap();
            let found = follow_sizes(&|held, _| draw(held), fixed, &part);
            assert_eq!(found.builder.used().contains("Width"), fault.is_empty(), "{fault}");
        }
    }

    #[test]
    fn branch_search_placed_sizes_free_only_the_axis_independent_of_a_profile_count() {
        let part = crate::Part { signature: "DSYM".into(), ..Default::default() };
        for fault in ["", "fixed", "mixed", "two counts", "offset", "fallback", "fixed cut", "trim", "lost mark", "stopped", "duplicate"] {
            let draw = |held: BTreeSet<String>, trial: bool| -> Result<Found> {
                let mut b = Builder::new();
                b.size_trial = trial;
                b.input("Width", "length", json!(850))?;
                let fixed = held.contains("Height");
                if !fixed {
                    b.input("Height", "length", json!(2000))?;
                }
                let span = if trial { json!("Width") } else { json!(850) };
                let head = if fault == "fixed" && !trial { json!("Height") } else { json!(2000) };
                let mut cut =
                    json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[span,0],[span,head],[0,head]],"from":0,"to":240});
                if fault == "fallback" {
                    cut["visible"] = json!("1");
                }
                b.data["forms"] = json!([cut,{"from":0,"to":span}]);
                b.data["symbols"] = json!([{"line":[[0,0],[span,0]]}]);
                if trial && !fixed {
                    b.need(if fault == "mixed" { "Height + Width" } else { "Height / 100" });
                    if fault == "two counts" {
                        b.need("Width / 70");
                    }
                } else if fixed {
                    match fault {
                        "fixed cut" => b.data["forms"][0]["profile"] = json!([[0, 0], [850, 0], [850, 2000], [0, 2000]]),
                        "trim" => b.data["forms"][1]["from"] = json!(1),
                        "lost mark" => b.data["symbols"] = json!([]),
                        "duplicate" => b.data["forms"].as_array_mut().unwrap().push(json!({"from":0,"to":850})),
                        _ => {}
                    }
                }
                let depth = if fault == "offset" { "Height / 15" } else { "0" };
                Ok(Found {
                    builder: b,
                    attempt: gdl::Attempt {
                        dialog: false,
                        depth: depth.into(),
                        stored: false,
                        stopped: [trial && !fixed, fixed && fault == "stopped"],
                    },
                    notes: Vec::new(),
                    held,
                })
            };
            let original = draw(BTreeSet::new(), false).unwrap();
            let found = follow_sizes(&|held, _| draw(held, true), original, &part);
            assert_eq!(found.builder.used().contains("Width"), fault.is_empty(), "{fault}");
            assert_eq!(found.held.contains("Height"), fault.is_empty(), "{fault}");
            assert_eq!(found.builder.used().contains("Height"), fault == "fixed", "{fault}");
        }
    }

    #[test]
    fn branch_search_placed_sizes_replay_once_and_keep_the_existing_cut() {
        let run = |held: BTreeSet<String>| {
            let mut builder = Builder::new();
            builder.input("Height", "length", json!(2200))?;
            let width = if held.contains("Width") {
                json!(900)
            } else {
                builder.input("Width", "length", json!(900))?;
                json!("Width")
            };
            builder.data["forms"] = json!([{"to":width},{"cuts":"host","void":true,"to":"Height"}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let fixed = || run(BTreeSet::from(["Width".to_owned()])).unwrap();
        let part = crate::Part::default();
        let found = follow_sizes(
            &|held, projections| {
                assert!(projections == SizeReplay::Draft);
                run(held)
            },
            fixed(),
            &part,
        );
        assert!(found.held.is_empty());
        let found = follow_sizes(&|_, _| panic!("both dimensions already follow the inputs"), found, &part);
        assert!(found.builder.used().contains("Width"));
        let broken = |held| {
            let mut next = run(held)?;
            next.builder.data["forms"][1] = json!({"to":"Height"});
            Ok(next)
        };
        assert!(follow_sizes(&|held, _| broken(held), fixed(), &part).held.contains("Width"));
    }

    #[test]
    fn branch_search_placed_sizes_require_the_same_axes_after_a_deferred_projection() {
        let part = crate::Part { signature: "WSYM".into(), ..Default::default() };
        for fault in ["", "already mapped", "missing", "axes", "pitch", "disabled", "plan", "both", "old axis", "old plan"] {
            let deferred = matches!(fault, "both" | "old axis" | "old plan");
            let draw = |held: BTreeSet<String>, full: bool| -> Result<Found> {
                let compact = !held.contains("Width");
                let mut b = Builder::new();
                b.input("Height", "length", json!(1200))?;
                let width = if compact {
                    b.input("Width", "length", json!(600))?;
                    json!("Width")
                } else {
                    json!(600)
                };
                let mut sill = json!({"plane":"xy","profile":[[0,0],[width,0],[width,50],[0,50]],"from":0,"to":40});
                if !compact || fault == "already mapped" || (full && fault != "missing") {
                    let mut map = json!({"projection":"box","points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]]});
                    if compact {
                        map["enabled"] = json!("Height > 0");
                        if fault == "axes" {
                            map["points"][1][0] = json!(2);
                        }
                        if fault == "disabled" {
                            map["enabled"] = json!("Height < 0");
                        }
                    }
                    sill["texture_map"] = map;
                }
                let bar = |z: i32| json!({"plane":"xy","profile":[[0,0],[width,0],[width,20],[0,20]],"from":z,"to":z+10});
                let cut = json!({"cuts":"host","void":true,"plane":"xz","profile":[[0,0],[width,0],[width,"Height"],[0,"Height"]]});
                b.data["forms"] = if compact {
                    let mut row = bar(250);
                    row["repeat"] = json!([[2, 0, 0, if fault == "pitch" { 201 } else { 200 }]]);
                    json!([cut, sill, row])
                } else {
                    json!([cut, sill, bar(250), bar(450)])
                };
                if deferred {
                    let mut extra = bar(100);
                    if full {
                        extra["texture_map"] = json!({"projection":"box","points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]]});
                        if !compact && fault == "old axis" {
                            extra["texture_map"]["points"][2][1] = json!(2);
                        }
                    }
                    b.data["forms"].as_array_mut().unwrap().push(extra);
                }
                b.data["symbols"] = json!([{"line":[[0,0],[width,0]]}]);
                if full && (fault == "plan" || !compact && fault == "old plan") {
                    b.data["symbols"][0]["line"][0][0] = json!(1);
                }
                b.deferred_projection = (!full).then_some(true);
                Ok(Found {
                    builder: b,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                    notes: Vec::new(),
                    held,
                })
            };
            let fixed = draw(BTreeSet::from(["Width".into()]), false).unwrap();
            let extra = std::cell::Cell::new(0);
            let retry = |held: BTreeSet<String>, mode| {
                if mode != SizeReplay::Draft {
                    extra.set(extra.get() + 1);
                }
                assert_eq!(mode == SizeReplay::Reference, held.contains("Width"));
                draw(held, mode != SizeReplay::Draft)
            };
            let got = follow_sizes(&retry, fixed, &part);
            assert_eq!(
                extra.get(),
                if matches!(fault, "already mapped" | "pitch") {
                    0
                } else if deferred {
                    2
                } else {
                    1
                },
                "{fault}"
            );
            assert_eq!(got.builder.used().contains("Width"), matches!(fault, "" | "already mapped" | "both"), "{fault}");
            assert!(got.builder.used().contains("Height"));
            assert!(got.builder.data["forms"][1].get("texture_map").is_some());
        }
    }

    #[test]
    fn branch_search_placed_wall_cut_rechecks_an_inherited_thickness() {
        let names = [host::WALL, host::REVEAL].map(str::to_owned);
        let like = BTreeSet::from(names.clone());
        for lose_cut in [false, true] {
            let calls = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>, probe: bool, both: bool, shape: Option<Structure>| {
                calls.set(calls.get() + 1);
                let live = !held.contains(host::WALL);
                assert!(held.contains(host::REVEAL) && !probe && shape.is_none());
                assert_eq!(live, both);
                let mut builder = Builder::new();
                builder.input("Width", "length", json!(900))?;
                let end = if live {
                    builder.input(host::WALL, "length", json!(300))?;
                    json!("Wall_Thickness / 2")
                } else {
                    json!(150)
                };
                builder.data["forms"] = json!([{"to":"Width"},{"cuts":"host","void":true,"to":end}]);
                if live && lose_cut {
                    // Same form count and all inputs, but the wall is no longer cut.
                    builder.data["forms"][1] = json!({"to":end});
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                    notes: Vec::new(),
                    held,
                })
            };
            let found = solve(&run, &names, &[], Some(&like), true, &gdl::Loaded::default()).unwrap();
            assert_eq!(found.held.contains(host::WALL), lose_cut);
            assert_eq!(found.builder.data["forms"][1]["cuts"], "host");
            assert_eq!(calls.get(), 2);
        }
    }

    #[test]
    fn branch_search_restores_wall_cut_inputs_only_by_rerunning_the_whole_object() {
        let run = |held: BTreeSet<String>| {
            let mut builder = Builder::new();
            let stopped = !held.contains("Count");
            if stopped {
                builder.input("Count", "integer", json!(1))?;
                builder.need("Count");
            }
            let depth = if held.contains("Sill") {
                json!(40)
            } else {
                builder.input("Sill", "length", json!(40))?;
                json!("Sill")
            };
            builder.data["forms"] = json!([{"cuts":"host","void":true,"to":depth}]);
            if !stopped {
                builder.data["forms"].as_array_mut().unwrap().push(json!({"to":100}));
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: Vec::new(),
                held,
            })
        };
        let held = ["Count", "Sill"].map(str::to_owned);
        let full = run(BTreeSet::from(held)).unwrap();
        let found = expand(&run, full, vec!["Sill".to_owned()]);
        assert_eq!(found.builder.used(), BTreeSet::from(["Sill".to_owned()]));
        assert_eq!(found.builder.data["forms"].as_array().unwrap().len(), 2);
        // A structural preview could not release either input. With the
        // whole script only the vertex count is needed for the wall cut.
        let both = BTreeSet::from(["Count", "Sill"].map(str::to_owned));
        let unexpected = |_: &BTreeSet<String>| -> BTreeSet<String> { panic!("restoring the cut should use the existing placement") };
        let found = restore_cut(&run, run(both.clone()).unwrap(), both.clone(), BTreeSet::new(), unexpected);
        assert_eq!(found.builder.used(), BTreeSet::from(["Sill".to_owned()]));
        assert_eq!(found.held, BTreeSet::from(["Count".to_owned()]));
        let no_cut = |held| {
            let mut lost = run(held)?;
            lost.builder.data["forms"][0]["cuts"] = json!(null);
            Ok(lost)
        };
        let found = restore_cut(&no_cut, run(both.clone()).unwrap(), both.clone(), BTreeSet::new(), unexpected);
        assert_eq!(found.held, both);
    }

    #[test]
    fn branch_search_restores_independent_switches_without_losing_a_depth_control() {
        let switches = ["A", "B", "C", "D"].map(str::to_owned);
        let run = |held: BTreeSet<String>| {
            let mut builder = Builder::new();
            builder.input("Depth", "length", json!(5))?;
            if !held.contains("D") {
                builder.unset.borrow_mut().insert("missing_height".to_owned());
            }
            let depth = if held.contains("C") { json!("Depth") } else { json!(5) };
            builder.data["forms"] = json!([{"to":depth}]);
            for name in switches.iter().filter(|n| !held.contains(*n)) {
                builder.input(name, "yesno", json!(true))?;
                builder.data["forms"].as_array_mut().unwrap().push(json!({"visible":name}));
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let start = run(switches.iter().cloned().collect()).unwrap();
        let result = expand(&run, start, switches.to_vec());
        assert_eq!(result.held, BTreeSet::from(["C".to_owned(), "D".to_owned()]));
        assert_eq!(result.builder.used(), BTreeSet::from(["A", "B", "Depth"].map(str::to_owned)));
    }

    #[test]
    fn branch_search_bounds_speculative_geometry_without_truncating_the_final_body() {
        let body = json!({"to":"Depth"});
        let mut b = Builder::new();
        b.byte_limit = super::super::SEARCH_DEFINITION;
        b.size = b.byte_limit - 1;
        assert!(b.push("forms", body.clone()).is_err());
        assert!(b.is_empty("forms"));
        let mut complete = Builder::new();
        complete.size = b.size;
        complete.push("forms", body.clone()).unwrap();
        assert_eq!(complete.data["forms"][0], body);
        complete.size = super::super::MAX_DEFINITION;
        assert!(complete.push("forms", body).is_err());
        assert_eq!(complete.data["forms"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn branch_search_cannot_trade_the_last_view_for_an_empty_definition() {
        let run = |held: BTreeSet<String>| -> Result<Found> {
            let mut builder = Builder::new();
            let visible = held.is_empty();
            if visible {
                builder.input("Detail", "integer", json!(1))?;
                builder.data["symbols"] = json!([{"line":[] }]);
                builder.need("Detail");
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false, visible] },
                notes: Vec::new(),
                held,
            })
        };
        let kept = narrow(&run, BTreeSet::new()).unwrap();
        assert!(kept.builder.has_geometry());
        assert!(kept.attempt.stopped[1]);
        let mut hole = run(BTreeSet::from(["Detail".to_owned()])).unwrap();
        assert!(hole.lacks() > kept.lacks());
        hole.builder.opening = true;
        assert!(hole.lacks() < kept.lacks());
    }

    #[test]
    fn branch_search_a_longer_drawing_must_keep_the_existing_dimension() {
        let make = |forms| {
            let mut builder = Builder::new();
            builder.input("Depth", "length", json!(7)).unwrap();
            builder.data["forms"] = forms;
            Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held: BTreeSet::new(),
            }
        };
        let before = make(json!([{"to":"Depth"}]));
        let frozen = make(json!([{"to":7}, {"to":1}]));
        let editable = make(json!([{"to":"Depth"}, {"to":1}]));
        assert!(!may_release(&before, &frozen));
        assert!(!retains(&before, &frozen, false, &[]));
        assert!(may_release(&before, &editable));
        assert!(retains(&before, &editable, false, &[]));
    }

    #[test]
    fn branch_search_retention_preserves_project2_and_its_own_switch() {
        let make = |projection: serde_json::Value| {
            let mut builder = Builder::new();
            builder.input("Show", "yesno", json!(true)).unwrap();
            builder.input("Extra", "yesno", json!(true)).unwrap();
            builder.data["forms"] = json!([{"visible":"Extra"}]);
            builder.data["symbols"] = json!([{"line":[],"visible":"Show"}]);
            builder.data["plan_forms"] = projection;
            builder
        };
        let released = BTreeSet::from(["Extra".to_owned()]);
        // A branch can turn an unconditional answer into a formula. It
        // cannot reverse the answer or freeze it again on a later pass.
        let switched = make(json!("Show"));
        for value in [0, 1] {
            let fixed = make(json!(value));
            assert!(preserves(&fixed, &switched, &released));
            assert!(!preserves(&switched, &fixed, &released));
            assert!(!keeps_views(&fixed, &make(json!(1 - value))));
            assert!(!preserves(&fixed, &make(json!(null)), &released));
        }
        // Show still appears in the symbol, but no longer controls the projection.
        assert!(!preserves(&switched, &make(json!("Extra")), &released));
        assert!(preserves(&switched, &make(json!("or(Show,Extra)")), &released));
    }

    #[test]
    fn branch_search_retention_checks_the_snaps_that_will_reach_the_plan() {
        let mut names: Vec<_> = (0..FEW).map(|i| format!("Unused_{i}")).collect();
        names.extend(["Offset".to_owned(), "Rise".to_owned()]);
        let run = |held: BTreeSet<String>| -> Result<Found> {
            let mut builder = Builder::new();
            builder.input("Input_span", "length", json!(5))?;
            builder.plan_points.push(json!({"at":["0","1"]}));
            let mut point = json!({"at":["Input_span","0"],"source_id":7});
            if !held.contains("Offset") {
                point["source_id"] = json!(8);
            }
            builder.projected_points.push(point);
            let rise = if held.contains("Rise") {
                json!(1)
            } else {
                builder.input("Rise", "length", json!(1))?;
                json!("Rise")
            };
            builder.data["forms"] = json!([{"to":rise}]);
            builder.data["symbols"] = json!([{"line":[["0","0"],["5","0"]]}]);
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let result = search(&run, &names, &[], None).unwrap();
        assert_eq!(result.held, BTreeSet::from(["Offset".to_owned()]));
        let before = result.builder;
        assert_eq!(before.retained_plan_points().len(), 2);
        let mut after = run(result.held).unwrap().builder;
        assert!(keeps_views(&before, &after));
        after.projected_points[0]["at"][0] = json!("5");
        assert!(!keeps_views(&before, &after));
        after.projected_points = before.projected_points.clone();
        after.plan_points.clear();
        assert!(!keeps_views(&before, &after));
        after.plan_points = before.plan_points.clone();
        after.size = super::super::MAX_DEFINITION;
        assert!(!keeps_views(&before, &after));
    }

    #[test]
    fn branch_search_large_plan_replays_once_and_rejects_lost_controls() {
        let run = |held: BTreeSet<String>, omit: bool| -> Result<Found> {
            let mut builder = Builder::new();
            builder.input("Input_span", "length", json!(200))?;
            builder.data["symbols"] = json!([{"line":[["0","0"],["Input_span","0"]]}]);
            if !held.contains("Input_side") {
                builder.input("Input_side", "yesno", json!(true))?;
                builder.data["symbols"][0]["visible"] = json!("Input_side");
                if omit {
                    builder.data["symbols"][0]["line"][1][0] = json!("200");
                }
            }
            Ok(Found {
                builder,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
                notes: Vec::new(),
                held,
            })
        };
        let chosen = BTreeSet::from(["Input_fixed".into(), "Input_side".into()]);
        let trial = BTreeSet::from(["Input_fixed".into(), "Input_pen".into()]);
        for omit in [true, false] {
            let count = std::cell::Cell::new(0);
            let result = retry_plan(
                &|held| {
                    count.set(count.get() + 1);
                    assert_eq!(held, BTreeSet::from(["Input_fixed".to_owned()]));
                    run(held, omit)
                },
                run(chosen.clone(), false).unwrap(),
                &trial,
            );
            assert_eq!(count.get(), 1);
            assert_eq!(result.held.contains("Input_side"), omit);
        }
    }

    #[test]
    fn branch_search_snap_expansion_preserves_an_ordered_sequence_of_anonymous_controls() {
        let plan = |names: &[&str]| {
            let mut b = Builder::new();
            for name in ["Input_x", "Input_y"] {
                b.input(name, "length", json!(50)).unwrap();
            }
            b.projected_points.extend(names.iter().map(|name| json!({"at":[name,"0"]})));
            b
        };
        let before = plan(&["Input_x", "Input_y"]);
        assert_eq!(before.retained_plan_points().len(), 2);
        assert!(keeps_plan(&before, &plan(&["0", "Input_x", "100", "Input_y"])));
        assert!(!keeps_plan(&before, &plan(&["Input_y", "Input_x"])));
        assert!(!keeps_plan(&before, &plan(&["Input_x", "Input_x"])));
        assert!(!keeps_plan(&plan(&["Input_x", "Input_x"]), &plan(&["Input_x"])));
    }

    #[test]
    fn branch_search_keeps_the_model_the_plan_and_dynamic_captions() {
        let mut b = Builder::new();
        b.data["forms"] = json!([{"to":100}]);
        b.data["symbols"] = json!([{"text":"{Code}"}]);
        let mut after = Builder::new();
        after.data["forms"] = json!([{"to":100}]);
        after.data["symbols"] = json!([{"line":[]}]);
        assert!(!keeps_views(&b, &after));
        after.data["symbols"] = b.data["symbols"].clone();
        assert!(keeps_views(&b, &after));
        after.data["forms"] = json!([]);
        assert!(!keeps_views(&b, &after));
        after.data["forms"] = b.data["forms"].clone();
        after.data["symbols"] = json!([]);
        assert!(!keeps_views(&b, &after));
    }

    #[test]
    fn library_review_counts_visible_marks_only_past_the_symbol_limit() {
        let mut b = Builder::new();
        let marks = b.data["symbols"].as_array_mut().unwrap();
        marks.resize(MAX_SYMBOLS, json!({}));
        assert!(!crowded(&b));
        b.data["symbols"].as_array_mut().unwrap().extend([json!({"mask":true}), json!({"fill":{"outlined":true}})]);
        assert!(!crowded(&b));
        b.data["symbols"].as_array_mut().unwrap().push(json!({"text":{"value":"name"}}));
        assert!(crowded(&b));
    }

    #[test]
    fn independent_measurements_survive_a_switch_outside_the_late_group() {
        let mut names = vec!["Mode".to_owned()];
        names.extend((1..FEW).map(|i| format!("Unused_{i}")));
        // Every subdivision tried by the bounded search contains a loop count.
        // The script needs the mode and the rise, but a change of depth or angle is harmless.
        for i in 0..32 {
            names.extend(["Count", "Depth", "Angle", "Ratio", "Rise"].map(|field| format!("{field}_{i}")));
        }
        let run = |held: BTreeSet<String>| -> Result<Found> {
            let mut b = Builder::new();
            for name in names.iter().filter(|name| !held.contains(*name)) {
                let kind = match name.split('_').next() {
                    Some("Depth" | "Rise") => "length",
                    Some("Angle") => "angle",
                    Some("Ratio") => "number",
                    _ => "integer",
                };
                b.input(name, kind, json!(1))?;
            }
            let stopped = (0..32).any(|i| !held.contains(&format!("Count_{i}")));
            if stopped {
                b.need("Mode");
                b.need("Rise_0");
            }
            let value = |name: &str| if held.contains(name) { json!(1) } else { json!(name) };
            b.data["forms"] = json!([{"from":value("Depth_0"),"to":value("Ratio_0")}]);
            b.data["symbols"] = json!([{"angle":value("Angle_0")}]);
            Ok(Found {
                builder: b,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: Vec::new(),
                held,
            })
        };
        let result = search(&run, &names, &[], None).unwrap();
        assert_eq!(result.attempt.stopped, [false; 2]);
        assert!(result.held.contains("Count_0") && result.held.contains("Rise_0"));
        assert_eq!(result.builder.used(), BTreeSet::from(["Depth_0", "Angle_0", "Ratio_0"].map(str::to_owned)));
    }

    #[test]
    fn independent_measurements_retry_the_surviving_view_before_the_budget_runs_out() {
        let mut names = vec!["Mode".to_owned()];
        names.extend((1..FEW).map(|i| format!("Unused_{i}")));
        for i in 0..32 {
            names.extend([format!("Count_{i}"), format!("Depth_{i}")]);
        }
        names.push("Offset".into());
        for (blocked, unset) in [(true, false), (true, true), (false, false)] {
            let calls = std::cell::Cell::new(0);
            let run = |held: BTreeSet<String>| -> Result<Found> {
                calls.set(calls.get() + 1);
                let mut builder = Builder::new();
                for name in names.iter().filter(|name| !held.contains(*name)) {
                    let length = name.starts_with("Depth_") || name == "Offset";
                    builder.input(name, if length { "length" } else { "integer" }, json!(1))?;
                }
                let value = |name: &str| if held.contains(name) { json!(1) } else { json!(name) };
                builder.data["symbols"] = json!([{"x":value("Offset")}]);
                builder.steps = 100;
                let mut stopped = false;
                if (0..32).any(|i| !held.contains(&format!("Count_{i}"))) {
                    // The plan uses the offset even before the first body.
                    stopped = true;
                    builder.need("Mode");
                } else {
                    builder.data["forms"] = json!([{"visible":"Mode", "to":value("Depth_0")}]);
                    if blocked && let Some(key) = ["Depth_0", "Depth_1"].into_iter().find(|k| !held.contains(*k)) {
                        builder.steps = if key == "Depth_0" { 40 } else { 60 };
                        builder.need("Mode");
                        builder.need(key);
                        stopped = true;
                    }
                    if unset && !held.contains("Offset") {
                        builder.unset.borrow_mut().insert("missing".into());
                    }
                }
                Ok(Found {
                    builder,
                    attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped; 2] },
                    notes: vec![],
                    held,
                })
            };
            let selected = search(&run, &names, &[], None).unwrap();
            let used = selected.builder.used();
            assert!(used.contains("Mode") && selected.builder.unset.borrow().is_empty());
            assert_eq!(used.contains("Offset"), !unset);
            assert_eq!(used.contains("Depth_0"), !blocked);
            assert!(calls.get() <= 1 + TRIES + 2);
        }
    }

    #[test]
    fn independent_measurements_cannot_trade_away_existing_geometry_or_controls() {
        let make = |release| {
            let mut b = Builder::new();
            b.input("Rise", "length", json!(1)).unwrap();
            if release {
                b.input("Extra", "length", json!(1)).unwrap();
            }
            b.data["forms"] = json!([{"to":"Rise"}]);
            b.data["symbols"] = json!([{"text":"unit"}]);
            b
        };
        let before = make(false);
        let released = BTreeSet::from(["Extra".to_owned()]);
        let mut after = make(true);
        assert!(!preserves(&before, &after, &released));
        after.data["forms"][0]["from"] = json!("Extra");
        assert!(preserves(&before, &after, &released));
        after.data["forms"][0]["to"] = json!(1);
        assert!(!preserves(&before, &after, &released));
        // A label reading the old height cannot compensate for a body
        // that stopped responding to it. Check the reverse as well.
        after.data["symbols"][0]["text"] = json!("Rise");
        assert_eq!(after.used(), BTreeSet::from(["Rise".into(), "Extra".into()]));
        assert!(!preserves(&before, &after, &released));
        after.data["forms"][0]["to"] = json!("Rise");
        let mut plan = make(false);
        plan.data["symbols"][0]["text"] = json!("Rise");
        assert!(preserves(&plan, &after, &released));
        after.data["symbols"][0]["text"] = json!("unit");
        assert!(!preserves(&plan, &after, &released));
        after.data["symbols"] = json!([{"line":[] }]);
        assert!(!preserves(&before, &after, &released));
    }

    #[test]
    fn independent_measurements_limit_retries_on_related_fields() {
        let fields = ["Input_Frame_A", "Input_Frame_B", "Input_Frame_C", "Input_Frame_D", "Input_Frame_E"];
        let editable = "Input_Slope";
        let held: BTreeSet<_> = fields.into_iter().chain([editable]).map(str::to_owned).collect();
        let calls = std::cell::Cell::new(0);
        let run = |held: BTreeSet<String>| -> Result<Found> {
            calls.set(calls.get() + 1);
            let mut b = Builder::new();
            b.steps = 20;
            // This member of the same group was already editable. It must remain so.
            b.input("Input_Frame_Length", "length", json!(5))?;
            b.data["forms"] = json!([{"to":"Input_Frame_Length"}]);
            let mut stopped = false;
            if let Some(name) = fields.into_iter().find(|name| !held.contains(*name)) {
                b.input(name, "number", json!(1))?;
                b.need(name);
                stopped = true;
            }
            if !held.contains(editable) {
                b.input(editable, "angle", json!(5))?;
                b.data["forms"][0]["angle"] = json!(editable);
            }
            Ok(Found {
                builder: b,
                attempt: gdl::Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [stopped, false] },
                notes: Vec::new(),
                held,
            })
        };
        let mut current = run(held.clone()).unwrap();
        calls.set(0);
        current.builder.steps = 100;
        let recovered = recover(&run, current, held.clone(), &BTreeSet::new());
        assert_eq!(calls.get(), 3);
        assert_eq!(recovered.builder.used(), BTreeSet::from(["Input_Frame_Length", editable].map(str::to_owned)));
        let current = run(held.clone()).unwrap();
        calls.set(0);
        let unchanged = recover(&run, current, held.clone(), &BTreeSet::new());
        assert_eq!(calls.get(), 1);
        assert_eq!(unchanged.held, held);
    }
}
