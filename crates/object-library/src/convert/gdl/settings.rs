//! What a part's parameter script makes of its parameters. Archicad runs it whenever one of them changes, so a value it works
//! out from others follows them, and nobody types it in.
use super::*;

/// How often one value may be set.
const MOST: usize = 32;

const UNKNOWN: &str = "UnassignedScalar_";

/// A delegated parameter script can also compute unrelated settings.
/// Do not assume that a missing scalar is zero. Keep each read independent,
/// even across macro calls. Array cells, records and names with underscores
/// (including host globals) keep their ordinary missing-input diagnostics.
pub(super) fn unknown_scalar(b: &Builder, name: &str) -> Option<String> {
    let n = b.size_unknowns.get()?;
    if !name.bytes().all(|c| c.is_ascii_alphanumeric()) || matches!(name, "a" | "b" | "zzyzx") {
        return None;
    }
    b.size_unknowns.set(Some(n.checked_add(1)?));
    Some(format!("{UNKNOWN}{n}"))
}

/// For a bounded check of the parameter script when a particular input is edited.
pub(super) const EDITING: &str = "\u{2}edited";

/// A pair of names in one condition is only a reason to check the reverse formula.
/// Preserve the spelling of the compared text even though identifiers are case insensitive.
fn edit_names(script: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut result = BTreeMap::<String, BTreeSet<String>>::new();
    const KEY: &str = "glob_modpar_name";
    if script.to_ascii_lowercase().matches(KEY).take(2).count() < 2 {
        return result;
    }
    for (_, line) in flow::lines(script).unwrap_or_default() {
        let lower = line.to_ascii_lowercase();
        let mut names = lower.match_indices(KEY).filter_map(|(i, _)| {
            let tail = line[i + KEY.len()..].trim_start().strip_prefix('=')?;
            let (field, _) = expr::quoted(tail)?;
            (field.len() <= 96).then_some(field)
        });
        if let (Some(a), Some(b), None) = (names.next(), names.next(), names.next()) {
            result.entry(a.to_lowercase()).or_default().insert(b.to_owned());
            result.entry(b.to_lowercase()).or_default().insert(a.to_owned());
        }
    }
    result
}

/// A value set, a number or a formula, or none where it can't be told, and where it holds.
type Set = (Option<String>, Option<String>);

/// Whether one of the `tests` holds whatever the inputs are. No test is one that always does.
pub(super) fn always<'a>(b: &Builder, tests: impl Iterator<Item = Option<&'a str>>) -> bool {
    let tests: Option<Vec<&str>> = tests.collect();
    tests.is_none_or(|tests| settled(&b.shared, &None, &format!("or({},0)", tests.join(","))) == Some(1.))
}

/// What the script has set by name.
#[derive(Default)]
pub(super) struct Settings(BTreeMap<String, Vec<Set>>);

impl Settings {
    /// `PARAMETERS name = value, …`. In a macro too it sets those of the part itself, once the script is over.
    pub(super) fn read(&mut self, b: &mut Builder, list: &str) -> Result<()> {
        let pairs = arguments_up_to(list, 1024)?;
        b.steps += pairs.len();
        for pair in pairs {
            let (name, value) = pair.split_once('=').ok_or("expected named parameters")?;
            let Ok(name) = expr::key(b, name) else { continue };
            // An unindexed array is an array expression, not a read
            // of an undefined scalar. Keep this output nonnumeric even
            // when an earlier assignment to the same target was scalar.
            let raw = value.trim();
            let array = expr::identifier(raw) && tagged(&b.vars, "array:", &raw.to_ascii_lowercase()).is_some();
            let value = if array { None } else { expr::rhs(b, value).ok().filter(|value| !value.starts_with('"')) };
            let own = self.0.entry(name).or_default();
            if b.guard.is_none() {
                own.clear();
            }
            if own.len() < MOST {
                own.push((value, b.guard.clone()));
            } else {
                *own = vec![(None, None)];
            }
        }
        Ok(())
    }

    /// The value each name comes to, one that some of the inputs leave alone over what it was `before`.
    fn finish(self, b: &Builder, before: &Variables) -> BTreeMap<String, String> {
        let one = |name: &str, own: Vec<Set>| {
            let always = always(b, own.iter().map(|(_, test)| test.as_deref()));
            let mut own = own.into_iter();
            let mut value = if always { own.next()?.0? } else { before.get(name)?.clone() };
            for (next, test) in own {
                let next = next?;
                if next != value {
                    value = b.shared.keep(format!("if({},{next},{value})", test?)).ok()?;
                }
            }
            Some(value)
        };
        self.0.into_iter().filter_map(|(name, own)| Some((one(&name, own)?, name))).map(|(value, name)| (name, value)).collect()
    }
}

/// An untouched arm of PARAMETERS reads the old switch. Such a read is
/// stable on a second evaluation only if it passes straight through and
/// every choice depends on an independent, unchanged selector.
fn flag_choice(shared: &Shared, value: &str, own: &str, selector: &impl Fn(&str) -> bool, left: &mut u8) -> bool {
    let Some(remaining) = left.checked_sub(1) else { return false };
    *left = remaining;
    if value == own || matches!(numeric(value), Some(0. | 1.)) {
        return true;
    }
    if let Some(local) = shared.formula(value) {
        return flag_choice(shared, &local, own, selector, left);
    }
    let Some(args) = value.strip_prefix("if").and_then(algebra::inner) else { return false };
    let Ok(args) = arguments(args) else { return false };
    let [test, yes, no] = args.as_slice() else { return false };
    selector(test) && flag_choice(shared, yes, own, selector, left) && flag_choice(shared, no, own, selector, left)
}

/// A direct assignment of the edited dimension, possibly clamped to an
/// independent lower bound. Keep that bound for comparison with VALUES.
pub(super) fn minimum(b: &Builder, expression: &str, size: &str) -> Option<String> {
    // Applying a lower bound twice changes nothing. A conditional path
    // is equivalent only if both arms preserve the same bound.
    fn walk(b: &Builder, expression: &str, size: &str, left: &mut usize) -> Option<String> {
        *left = left.checked_sub(1)?;
        if expression == size {
            return Some(String::new());
        }
        let open = |s: &str| b.shared.formula(s).unwrap_or_else(|| s.to_owned());
        let expr = open(expression);
        let args = arguments(algebra::inner(expr.strip_prefix("if")?)?).ok()?;
        let [test, yes, no] = args.as_slice() else { return None };
        let prior = walk(b, no, size, left)?;
        if let Some((own, "<", lower)) = algebra::sides(&open(test))
            && own == *no
            && lower == *yes
        {
            let mut result = String::new();
            let locals = b.shared.list.borrow();
            access::expand(&locals, yes, locals.len(), 0, &mut result).ok()?;
            if words(&result).any(|s| matches!(s, "Width" | "Height")) || !prior.is_empty() && prior != result {
                return None;
            }
            return Some(result);
        }
        (walk(b, yes, size, left)? == prior).then_some(prior)
    }
    walk(b, expression, size, &mut 32)
}

impl Context<'_> {
    /// What the parameter script sets with the values `vars`. One that can't be read to its end has set what comes before that.
    pub(super) fn settings(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
    ) -> BTreeMap<String, String> {
        self.assignments(b, entry, scripts, vars, 0, None)
    }

    /// A conditional DIM can make the two branches of a parameter script
    /// disagree on a local array's shape. For a delegated opening only,
    /// try both values of a direct yes/no input and retain assignments
    /// identical in both complete runs. Do not select by the placed value.
    pub(super) fn assignments(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
        splits: u8,
        written: Option<&mut BTreeSet<String>>,
    ) -> BTreeMap<String, String> {
        self.assignment_pass(b, entry, scripts, vars, splits, written).0
    }

    fn assignment_pass(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
        splits: u8,
        written: Option<&mut BTreeSet<String>>,
    ) -> (BTreeMap<String, String>, bool) {
        let marks = ["forms", "symbols"].map(|key| b.data[key].as_array().map_or(0, Vec::len));
        let own = (b.steps, b.size, b.needs.take(), b.unset.take(), self.projection.clone(), self.issues.len());
        let told = (self.seen.clone(), self.remaining, self.view_options_missing, self.uses_preview);
        b.vars.clone_from(vars);
        self.settings = Some(Settings::default());
        let origin = self.origins[0].clone();
        let probe = b.opening && b.size_trial && scripts.by_role.get("VLSC").is_none_or(|s| s.trim().is_empty());
        let prior = b.size_unknowns.replace(probe.then_some(0));
        // What it stops at is no loss to the drawing.
        let complete = self.run(b, entry, scripts, "VLSC", origin).is_ok();
        if b.size_unknowns.replace(prior).is_some_and(|count| count > 0) {
            // Require placement comparison of both drawings, including
            // the active cuts, even for an equal number of output forms.
            b.size_choices = true;
        }
        if !complete && let Some(access) = &mut self.access {
            access.partial = true;
        }
        let split = if !complete && splits != 0 && b.size_trial && b.opening && self.access.is_none() && self.lists.is_none() {
            b.structural().into_iter().find(|field| {
                field
                    .strip_prefix("Input_")
                    .is_some_and(|name| scripts.fields.get(name).is_some_and(|p| p.0 == "yesno") && vars.get(name) == Some(field))
            })
        } else {
            None
        };
        self.drawn(b, marks);
        // The extra pass has one work budget for its settings and both views.
        if !b.size_trial {
            b.steps = own.0;
        }
        (b.size, self.projection) = (own.1, own.4);
        b.needs = own.2.into();
        if b.size_trial {
            b.unset.borrow_mut().extend(own.3);
        } else {
            b.unset = own.3.into();
        }
        self.issues.truncate(own.5);
        (self.seen, self.remaining, self.view_options_missing, self.uses_preview) = told;
        b.guard = None;
        b.surface.clear();
        b.cuts.clear();
        b.groups = 0;
        b.shared.choice.take();
        let set = self.settings.take().unwrap_or_default();
        if let Some(all) = written {
            // Include conditional and unsupported writes, even when
            // finish cannot express the assignment as a formula.
            all.extend(set.0.keys().cloned());
        }
        if !complete && b.size_trial {
            let Some(input) = split else { return (BTreeMap::new(), false) };
            b.size_choices = true;
            let name = &input["Input_".len()..];
            let mut arm = |value: &str| {
                let mut fixed = vars.clone();
                fixed.insert(name.to_owned(), value.to_owned());
                self.assignments(b, entry, scripts, &fixed, splits - 1, None)
            };
            let mut yes = arm("1");
            if yes.is_empty() {
                return (yes, false);
            }
            let no = arm("0");
            yes.retain(|name, value| no.get(name) == Some(value));
            return (yes, false);
        }
        (set.finish(b, vars), complete)
    }

    /// The stored horizontal length can be a private projection of a
    /// dimension. Dividing by the projection factor is valid only when the
    /// short length drives the edit. Prove the reverse assignment from the
    /// script itself for both dimension and angle edits.
    fn projected_dimension(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        inputs: &Variables,
        dimension: &str,
        formula: &str,
    ) -> Option<(String, String, String)> {
        let size = dimension.to_ascii_lowercase();
        let own = inputs.get(&size)?;
        let expression = b.shared.formula(formula).unwrap_or_else(|| formula.to_owned());
        let quotient = if let Some(test) = expression.strip_prefix("if").and_then(algebra::inner) {
            let parts = arguments(test).ok()?;
            let [when, yes, no] = parts.as_slice() else {
                return None;
            };
            // A private mode flag can leave the true dimension unchanged.
            // Never ignore a user choice or a different alternative.
            let flag = when.strip_prefix("not").and_then(algebra::inner).unwrap_or(when).strip_prefix("Input_")?;
            if !scripts.titles.get(flag)?.hidden || scripts.fields.get(flag)?.0 != "yesno" {
                return None;
            }
            if *no == own {
                *yes
            } else if *yes == own {
                *no
            } else {
                return None;
            }
        } else {
            expression.as_str()
        };
        let (source, "/", factor) = algebra::sides(quotient)? else {
            return None;
        };
        let projected = algebra::inner(source)?.strip_prefix("Input_")?.strip_suffix(" / 1000")?;
        let &("length", stored) = scripts.fields.get(projected)? else {
            return None;
        };
        if !scripts.titles.get(projected)?.hidden || inputs.get(projected)? != source {
            return None;
        }
        let trig = factor.strip_prefix("cos").or_else(|| factor.strip_prefix("sin")).and_then(algebra::inner)?;
        let names = b.shared.reads(vec![trig]);
        let mut fields = names.iter().filter_map(|s| s.strip_prefix("Input_"));
        let angle = fields.next()?;
        if fields.next().is_some() || scripts.fields.get(angle)?.0 != "angle" {
            return None;
        }
        let mut edit = |mut vars: Variables, name: &str| {
            vars.insert(EDITING.into(), name.to_owned());
            let mut changed = self.settings(b, entry, scripts, &vars);
            if changed.contains_key(&size) {
                return None;
            }
            changed.remove(projected)
        };
        let forward = edit(inputs.clone(), dimension)?;
        let (length, "*", by) = algebra::sides(&forward)? else {
            return None;
        };
        if length != own || by != factor || edit(inputs.clone(), angle)? != forward {
            return None;
        }
        let mut fixed = inputs.clone();
        let part = entry.part.as_ref()?;
        fixed.values.insert(size.clone(), (*part.sizes_mm.get(dimension)? / 1000.).to_string());
        fixed.values.insert(angle.into(), scripts.fields.get(angle)?.1.to_string());
        let default = number_of(&edit(fixed, dimension)?)?;
        if (default - stored / 1000.).abs() >= 1e-6 {
            return None;
        }
        // Preserve the driver's original expression for explicit overrides
        // of the projected length. For edits to the true dimension or the
        // angle alone, the projection still carries its stored value.
        let follows = format!("(Input_{projected})=({stored})");
        let length = limited(format!("if({follows},{own},{formula})")).ok()?;
        let derived = limited(format!("if({follows},{forward},{source})")).ok()?;
        Some((projected.into(), length, derived))
    }

    /// Indexed assignments can depend on which dimension the user changed.
    /// Run each such edit from the original parameter table. PARAMETERS takes
    /// effect on the next interpretation, never while evaluating the script.
    fn driven_cells(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        inputs: &Variables,
        fixed: &Variables,
    ) -> BTreeMap<String, String> {
        let mut updates = BTreeMap::new();
        let Some(part) = &entry.part else { return updates };
        for (driver, input) in dimensions(part) {
            if !inputs.contains_key(input) {
                continue;
            }
            let edit = |vars: &Variables| {
                let mut vars = vars.clone();
                vars.insert(EDITING.into(), driver.to_owned());
                vars
            };
            let placed = self.settings(b, entry, scripts, &edit(fixed));
            if !placed.keys().any(|key| key.contains('[')) {
                continue;
            }
            let live = self.settings(b, entry, scripts, &edit(inputs));
            let mut cells = BTreeMap::new();
            let mut inconsistent = BTreeSet::new();
            for (key, value) in live {
                let Some((table, _)) = key.split_once('[') else { continue };
                if !b.shared.reads(vec![&value]).contains(input) {
                    continue;
                }
                let before = scripts.constants.get(&key).and_then(|v| number_of(v));
                let after = placed.get(&key).and_then(|v| number_of(v));
                if !before.zip(after).is_some_and(|(x, y)| (x - y).abs() < 1e-9)
                    || updates.get(&key).is_some_and(|previous| previous != &value)
                {
                    inconsistent.insert(table.to_owned());
                    continue;
                }
                cells.insert(key, value);
            }
            // Keep a manually adjusted array intact, even if some of its
            // entries happen to coincide with the computed positions.
            cells.retain(|key, _| key.split_once('[').is_some_and(|(name, _)| !inconsistent.contains(name)));
            updates.extend(cells);
        }
        updates
    }

    /// Rename only the axis being edited to Width. The other starts as an
    /// independent Height, so equal defaults do not prove a reciprocal link.
    fn paired_edits(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        inputs: &Variables,
        same: &BTreeSet<String>,
    ) -> Option<BTreeMap<String, String>> {
        let (width, height) = (inputs.get("a")?, inputs.get("b")?);
        if width != "(Width / 1000)" || height != "(Height / 1000)" {
            return None;
        }
        let mut vars = inputs.clone();
        vars.insert(EDITING.into(), "A".into());
        let mut written = BTreeSet::new();
        let mut x = self.assignments(b, entry, scripts, &vars, 0, Some(&mut written));
        if !written.contains("a") {
            x.insert("a".into(), width.clone());
        }
        vars.insert(EDITING.into(), "B".into());
        vars.insert("a".into(), height.clone());
        vars.insert("b".into(), width.clone());
        written.clear();
        let mut y = self.assignments(b, entry, scripts, &vars, 0, Some(&mut written));
        if !written.contains("b") {
            y.insert("b".into(), width.clone());
        }
        if x.get("a") != y.get("a") || x.get("b") != y.get("b") || same.iter().any(|name| x.get(name) != y.get(name)) {
            return None;
        }
        b.paired_minima = Some([minimum(b, x.get("a")?, width)?, minimum(b, x.get("b")?, width)?]);
        Some(x)
    }

    /// The `inputs` of a part, those its parameter script works out from others as their formulas. Each has to come to the value
    /// the part has.
    pub(super) fn settle(&mut self, b: &mut Builder, entry: &Entry, scripts: &source::Scripts, inputs: &mut Variables) -> bool {
        let script = scripts.by_role.get("VLSC").map_or("", String::as_str);
        // A door or window may have only a master that delegates all three
        // sections to a macro. Its reserved dimensions are otherwise constants.
        let delegated = script.trim().is_empty();
        let dimension = |name: &str| name.starts_with("ac_") && scripts.fields.get(name).is_some_and(|(kind, _)| *kind == "length");
        if delegated && !b.size_trial {
            return false;
        }
        let Some(part) = &entry.part else { return false };
        let cells = b.size_trial && !b.opening && !delegated;
        let mut updates = BTreeMap::new();
        let same = if cells { None } else { self.loaded.settled.borrow().clone() };
        let same = same.unwrap_or_else(|| {
            let mut fixed = inputs.clone();
            let number = |kind: &str, x: f64| if kind == "length" { x / 1000. } else { x };
            fixed.values.extend(scripts.fields.iter().map(|(name, &(kind, x))| (name.clone(), number(kind, x).to_string())));
            fixed.values.extend(part.sizes_mm.iter().map(|(name, mm)| (name.to_lowercase(), (mm / 1000.).to_string())));
            if cells {
                updates = self.driven_cells(b, entry, scripts, inputs, &fixed);
            }
            let live = (self.wall.clone(), self.frame_depth.clone());
            for (name, value) in &mut self.wall {
                *value = super::super::host::known(part, name).unwrap_or(0.).to_string();
            }
            self.frame_depth = live.1.as_ref().map(|depth| {
                let own = scripts.fields.get(super::super::host::FRAME).map(|(_, mm)| (mm / 1000.).to_string());
                own.filter(|_| number_of(depth).is_none()).unwrap_or_else(|| depth.clone())
            });
            let set = self.settings(b, entry, scripts, &fixed);
            (self.wall, self.frame_depth) = live;
            let agrees = |(name, value): (String, String)| {
                let &(kind, x) = scripts.fields.get(&name)?;
                let value = number_of(&value)?;
                ((value - number(kind, x)).abs() < 1e-6).then_some(name)
            };
            let same: BTreeSet<String> = set.into_iter().filter_map(agrees).collect();
            self.loaded.settled.replace(Some(same.clone()));
            same
        });
        if cells && updates.is_empty() {
            return false;
        }
        b.driven.extend(updates.keys().filter_map(|cell| cell.split_once('[').map(|(key, _)| (key.to_owned(), Derived::Cells))));
        if cells && same.is_empty() {
            inputs.values.extend(updates);
            return true;
        }
        let paired = b.size_trial && b.opening && !delegated;
        if same.is_empty() && !paired || delegated && !same.iter().any(|name| dimension(name)) {
            return false;
        }
        // Two independent flags cost at most seven script evaluations
        // including the failed prefixes, charged to one step budget.
        let flags = !b.size_trial && !delegated && same.iter().any(|key| scripts.fields.get(key).is_some_and(|p| p.0 == "yesno"));
        let mut written = BTreeSet::new();
        let (mut set, complete) = if paired {
            let Some(set) = self.paired_edits(b, entry, scripts, inputs, &same) else { return false };
            (set, false)
        } else {
            self.assignment_pass(b, entry, scripts, inputs, if delegated { 2 } else { 0 }, flags.then_some(&mut written))
        };
        if delegated {
            if b.size_choices {
                let dimensions = set.iter().filter(|(key, _)| dimension(key) || matches!(key.as_str(), "a" | "b"));
                let reads = b.shared.reads(dimensions.map(|(_, value)| value.as_str()).collect());
                if reads.iter().any(|key| key.starts_with(UNKNOWN)) {
                    return false;
                }
            }
            // A custom profile may drive A and B in the other direction. Only
            // accept a direct length assignment, confirmed at the placed size.
            // Equal numbers alone say nothing about the direction of the link.
            let source = |key: &str, input: &str, size: &str| {
                if !same.contains(key) || !inputs.contains_key(input) {
                    return None;
                }
                let formula = set.get(key)?;
                let driver = words(formula).find(|word| word.starts_with("Input_"))?;
                let field = driver.strip_prefix("Input_")?;
                let &(kind, mm) = scripts.fields.get(field)?;
                (kind == "length" && part.sizes_mm.get(size) == Some(&mm) && inputs.get(field) == Some(formula)).then(|| driver.to_owned())
            };
            b.size_sources = [source("a", "Width", "A"), source("b", "Height", "B")];
        }
        let edits = edit_names(script);
        let mut reverse = BTreeMap::new();
        let selector = |test: &str| {
            let (field, kind) = match algebra::sides(test) {
                Some((field, "=", n)) if numeric(n).is_some_and(|x| x.fract() == 0.) => (field, "integer"),
                None => (test, "yesno"),
                _ => return false,
            };
            field.strip_prefix("Input_").is_some_and(|key| {
                !written.contains(key)
                    && inputs.get(key).is_some_and(|value| value == field)
                    && scripts.fields.get(key).is_some_and(|p| p.0 == kind)
            })
        };
        set.retain(|name, value| {
            if paired && matches!(name.as_str(), "a" | "b") {
                // Both lower bounds are enforced on the shared native input.
                *value = inputs["a"].clone();
                return true;
            }
            if !same.contains(name) {
                return false;
            }
            // One that is only kept in bounds is still typed in.
            let reads = b.shared.reads(vec![value]);
            if delegated {
                // Never replace a user's input with a macro's current setting.
                // Only reconnect a checked host dimension to the native size.
                return dimension(name)
                    && (reads.contains("Width")
                        || reads.contains("Height")
                        || b.size_sources.iter().flatten().any(|source| reads.contains(source)));
            }
            let own = format!("Input_{name}");
            if reads.contains(&own) {
                return flags
                    && complete
                    && !edits.contains_key(name)
                    && scripts.fields.get(name).is_some_and(|p| p.0 == "yesno")
                    && inputs.get(name) == Some(&own)
                    && flag_choice(&b.shared, value, &own, &selector, &mut 128);
            }
            // A script may compute the end from the origin and the distance on opening,
            // yet hold the end still and recompute the distance when the origin moves.
            // Verify that reverse dependency before keeping the end as an input.
            if let Some(drivers) = edits.get(name) {
                for driver in drivers {
                    let source = format!("Input_{}", driver.to_lowercase());
                    if !reads.contains(&source) || (reverse.len() >= 2 && !reverse.contains_key(driver)) {
                        continue;
                    }
                    let edited = reverse.entry(driver).or_insert_with(|| {
                        let mut vars = inputs.clone();
                        vars.insert(EDITING.into(), driver.clone());
                        self.settings(b, entry, scripts, &vars)
                    });
                    if !edited.contains_key(name)
                        && reads.iter().filter_map(|s| edited.get(s.strip_prefix("Input_")?)).any(|other| {
                            let back = b.shared.reads(vec![other]);
                            back.contains(&own) && back.contains(&source)
                        })
                    {
                        return false;
                    }
                }
            }
            true
        });
        if !delegated && !set.is_empty() {
            for (dimension, _) in dimensions(part) {
                let key = dimension.to_ascii_lowercase();
                if let Some(value) = set.get(&key)
                    && let Some((hidden, length, projection)) = self.projected_dimension(b, entry, scripts, inputs, dimension, value)
                    && !set.contains_key(&hidden)
                {
                    set.insert(key, length);
                    set.insert(hidden, projection);
                }
            }
        }
        if !updates.is_empty() {
            // The same layout can store its overall size twice, and keep a
            // hidden copy of a row count. The settled assignment must have
            // reproduced the stored value. The latter must also have been
            // symbolic on entry: freezing it to its own number proves nothing.
            for (name, value) in &set {
                let Some(&(kind, stored)) = scripts.fields.get(name) else { continue };
                if kind == "length" {
                    if let Some((_, axis)) = dimensions(part).into_iter().find(|(_, axis)| *value == format!("({axis} / 1000)")) {
                        b.driven.insert(name.clone(), Derived::Dimension(axis));
                    }
                } else if kind == "integer" && inputs.get(name) == Some(&format!("Input_{name}")) && number_of(value) == Some(stored) {
                    b.driven.insert(name.clone(), Derived::Count);
                }
            }
        }
        let changed = !set.is_empty() || !updates.is_empty();
        inputs.values.extend(set);
        inputs.values.extend(updates);
        changed
    }
}

fn number_of(value: &str) -> Option<f64> {
    number(value).ok()
}

#[test]
fn opening_master_array_parameters_do_not_invent_scalar_outputs() {
    let mut b = Builder::new();
    b.vars.insert("array:panes".into(), "0,0".into());
    b.vars.insert("panes[1][1]".into(), "2.5".into());
    let mut settings = Settings::default();
    settings.read(&mut b, "span=panes[1][1], fixed=2, outline = PANES, fixed = panes").unwrap();
    let result = settings.finish(&b, &b.vars);
    assert_eq!(result, BTreeMap::from([("span".to_owned(), "2.5".to_owned())]));
    assert!(b.unset.borrow().is_empty());
    Settings::default().read(&mut b, "span=unknown").unwrap();
    assert!(b.unset.borrow().contains("unknown"));
}

#[test]
fn placed_guid_tests_distinguish_placements_from_defaults_in_the_parameter_script() {
    let mut opening: Opening = serde_json::from_str("{}").unwrap();
    opening.assigned = true;
    let entry = Entry { path: "Entry.gsm".into(), part: Some(Part::default()), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert(
        "VLSC".into(),
        "blank = (GLOB_INTGUID = '' | GLOB_INTGUID = '{00000000-0000-0000-0000-000000000000}')\n\
         if not(blank) then parameters opening_width = 1.25"
            .into(),
    );
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut ctx = Context::new(&catalog, &loaded, &mut issues);
    ctx.opening = Some(&opening);
    let mut b = Builder::new();
    b.size_trial = true;
    let given = ctx.settings(&mut b, &entry, &scripts, &Variables::default());
    assert_eq!(given["opening_width"], "1.25");
    assert!(b.unset.borrow().is_empty(), "{:?}", b.unset);
    ctx.opening = None;
    ctx.settings(&mut b, &entry, &scripts, &Variables::default());
    assert!(b.unset.borrow().contains("glob_intguid"));
}

#[test]
fn placed_guid_tests_keep_nonempty_comparisons_and_reads_unresolved() {
    let mut b = Builder::new();
    b.vars.assigned = true;
    for (formula, value) in [
        ("glob_intguid <> ''", "1"),
        ("glob_intguid # '{00000000-0000-0000-0000-000000000000}'", "1"),
        ("glob_intguid = '' or glob_intguid = ''", "0"),
    ] {
        assert_eq!(expr::expr(&b, formula).unwrap(), value, "{formula}");
        assert!(b.unset.borrow().is_empty());
    }
    for formula in ["glob_intguid", "glob_intguid = 'id'", "glob_intguid = '' + 'id'"] {
        b.unset.take();
        let _ = expr::rhs(&b, formula);
        assert!(b.unset.borrow().contains("glob_intguid"), "{formula}");
    }
}

#[test]
fn plan_points_independent_selectors_keep_the_unchanged_arm_of_a_switch() {
    let settled = |body: &str| {
        let entry = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let mut b = Builder::new();
        b.shared.on = true;
        let mut inputs = Variables::default();
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("VLSC".into(), body.into());
        for (key, kind) in [("mode", "integer"), ("detail", "yesno"), ("guide", "yesno")] {
            scripts.scalar(key, kind, 1.).unwrap();
            inputs.insert(key.into(), format!("Input_{key}"));
        }
        ctx.settle(&mut b, &entry, &scripts, &mut inputs);
        b.shared.reads(vec![&inputs["guide"]])
    };
    let script = "if mode = 1 then\nif detail then\nguide = 1\nelse\nguide = 0\nendif\nendif\nparameters guide = guide";
    let uses = settled(script);
    for key in ["Input_guide", "Input_detail", "Input_mode"] {
        assert!(uses.contains(key), "{uses:?}");
    }
    for rejected in [
        format!("{script}\nparameters detail = guide"),
        format!("{script}\nunknown_statement"),
        "if guide then parameters guide = 1".into(),
        "if mode = 2 then parameters guide = 1-guide".into(),
    ] {
        let reads = settled(&rejected);
        assert!(reads.contains("Input_guide") && !reads.contains("Input_mode") && !reads.contains("Input_detail"), "{rejected}: {reads:?}");
    }
}

#[test]
fn opening_master_keeps_only_assignments_agreed_by_all_array_declarations() {
    let trial = |tail: &str, switches| {
        let entry = Entry { path: "Seat.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert(
            "VLSC".into(),
            format!("dim items[2]\nif side | topPanel then\ndim items[]\nendif\nparameters inner = a - 0.12\n{tail}"),
        );
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let mut b = Builder::new();
        b.size_trial = true;
        b.opening = true;
        b.shared.on = true;
        let mut vars = Variables::default();
        vars.insert("a".into(), "(Width / 1000)".into());
        for key in ["side", "toppanel"] {
            let input = format!("Input_{key}");
            b.input(&input, "yesno", json!(false)).unwrap();
            scripts.scalar(key, "yesno", 0.).unwrap();
            vars.insert(key.to_owned(), input);
        }
        let set = ctx.assignments(&mut b, &entry, &scripts, &vars, switches, None);
        assert!(b.shared.answers.is_empty());
        set.get("inner").cloned()
    };
    assert!(trial("", 2).is_some_and(|formula| formula.contains("Width")));
    assert!(trial("", 1).is_none());
    assert!(trial("if side then parameters inner = a - 0.13", 2).is_none());
    assert!(trial("if topPanel then unknown_statement", 2).is_none());
}

#[test]
fn opening_master_accepts_repeated_limits_only_if_both_arms_agree() {
    let b = Builder::new();
    let clamp = |size: &str, limit: &str| format!("if(({size})<({limit}),{limit},{size})");
    let once = clamp("d", "edge");
    let twice = clamp(&once, "edge");
    let branch = format!("if(flag,{once},{twice})");
    assert_eq!(minimum(&b, &clamp(&branch, "edge"), "d").as_deref(), Some("edge"));
    assert!(minimum(&b, &clamp(&branch, "another"), "d").is_none());
    assert!(minimum(&b, &format!("if(flag,{once},d)"), "d").is_none());
}

#[test]
fn opening_master_links_axes_only_for_reciprocal_dimension_edits_in_a_macro() {
    let run = |rules: &str| {
        let part = Part { signature: "WSYM".into(), sizes_mm: [("A".into(), 1150.), ("B".into(), 1150.)].into(), ..Part::default() };
        let entry = |path: &str| Entry { path: path.into(), part: Some(part.clone()), ..Entry::default() };
        let catalog = Catalog { entries: vec![entry("Size.gsm")], ..Catalog::default() };
        let loaded = Loaded::default();
        let mut called = source::Scripts::default();
        called.by_role.insert("VLSC".into(), rules.into());
        loaded.macros.borrow_mut().insert(("size".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("VLSC".into(), "call 'Size' parameters a=a, b=b".into());
        let mut inputs = Variables::default();
        let mut b = Builder::new();
        b.shared.on = true;
        b.size_trial = true;
        b.opening = true;
        for (key, name) in [("a", "Width"), ("b", "Height")] {
            scripts.scalar(key, "length", 1150.).unwrap();
            b.input(name, "length", json!(1150.)).unwrap();
            inputs.insert(key.into(), format!("({name} / 1000)"));
        }
        let mut issues = Vec::new();
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        ctx.settle(&mut b, &entry("Pivot.gsm"), &scripts, &mut inputs) && b.paired_minima.is_some() && inputs["a"] == inputs["b"]
    };
    let x = "if glob_modpar_name='A' then parameters b=a";
    let y = "if glob_modpar_name='B' then parameters a=b";
    assert!(run(&format!("{x}\n{y}")));
    assert!(!run(x));
    assert!(!run("parameters a=b"));
    assert!(!run(&format!("{x}+0.07\n{y}")));
    assert!(!run(&format!("{x}\n{y}\nunknown_statement")));
}

#[test]
fn opening_master_unset_scalar_cannot_supply_a_dimension_or_its_guard() {
    let run = |tail: &str| {
        let part = Part { signature: "WSYM".into(), sizes_mm: [("A".into(), 900.)].into(), ..Part::default() };
        let entry = Entry { path: "Panel.gsm".into(), part: Some(part), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.scalar("a", "length", 900.).unwrap();
        scripts.scalar("ac_span", "length", 840.).unwrap();
        scripts.by_role.insert("1DSC".into(), format!("spare = stray\nparameters ac_span = a - 0.06\n{tail}"));
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let mut b = Builder::new();
        b.shared.on = true;
        b.size_trial = true;
        b.opening = true;
        b.input("Width", "length", json!(900)).unwrap();
        let mut inputs = Variables::default();
        inputs.insert("a".into(), "(Width / 1000)".into());
        inputs.insert("ac_span".into(), "0.84".into());
        let live = ctx.settle(&mut b, &entry, &scripts, &mut inputs);
        assert!(b.size_choices);
        assert!(b.size_unknowns.get().is_none());
        let clean = b.unset.borrow().is_empty();
        let reads = b.shared.reads(vec![&inputs["ac_span"]]);
        assert!(!reads.iter().any(|s| s.starts_with(UNKNOWN)));
        // A later drawing must still report its own missing inputs.
        expr::rhs(&b, "stray").unwrap();
        assert!(b.unset.borrow().contains("stray"));
        live && clean && reads.contains("Width")
    };
    assert!(run("parameters label = spare + 1"));
    assert!(!run("parameters ac_span = a - 0.06 + spare"));
    assert!(!run("if a > 1 then parameters ac_span = a + spare"));
    assert!(!run("if spare then parameters ac_span = a - 0.12"));
    assert!(!run("parameters label = glob_unknown"));
}

#[test]
fn opening_master_delegates_the_parameter_script_to_its_macro() {
    let run = |width: f64, tail: &str, trial: bool| {
        let part = Part { signature: "DSYM".into(), placeable: true, ..Part::default() };
        let entry = |path: &str| Entry { path: path.into(), part: Some(part.clone()), ..Entry::default() };
        let catalog = Catalog { entries: vec![entry("Insert.gsm")], ..Catalog::default() };
        let loaded = Loaded::default();
        let mut called = source::Scripts::default();
        called.by_role.insert("VLSC".into(), format!("parameters ac_inner_width = a - 0.1, ac_inner_height = b - 0.1\n{tail}"));
        called.by_role.insert("3DSC".into(), "block ac_inner_width, ac_inner_height, 0.06".into());
        called.by_role.insert("2DSC".into(), "line2 0,0,ac_inner_width,0".into());
        loaded.macros.borrow_mut().insert(("insert".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), "call 'Insert' parameters all".into());
        let mut b = Builder::new();
        b.size_trial = trial;
        b.shared.on = true;
        for (key, name, size) in [("a", "Width", 900.), ("b", "Height", 2100.)] {
            scripts.scalar(key, "length", size).unwrap();
            b.input(name, "length", json!(size)).unwrap();
            b.vars.insert(key.into(), format!("({name} / 1000)"));
        }
        for (key, size) in [("ac_inner_width", width), ("ac_inner_height", 2000.)] {
            scripts.scalar(key, "length", size).unwrap();
            b.vars.insert(key.into(), (size / 1000.).to_string());
        }
        let mut issues = Vec::new();
        assert!(host::delegates_sizes(&scripts));
        let result = translate(&catalog, &loaded, &entry("Door.gsm"), &scripts, &mut b, &mut issues, false);
        if !tail.is_empty() {
            assert_eq!(result.err().as_deref(), Some("no verified opening dimensions"));
            return [false, false];
        }
        let attempt = result.unwrap();
        assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
        let read = b.read();
        [read.contains("Width"), read.contains("Height")]
    };
    assert_eq!(run(800., "", false), [false, false]);
    assert_eq!(run(800., "", true), [true, true]);
    // The width stored in the placement disagrees with the computed one.
    assert_eq!(run(750., "", true), [false, true]);
    // An interrupted macro might have overwritten either size later on.
    assert_eq!(run(800., "unknown_statement", true), [false, false]);
}

#[test]
fn opening_master_compact_rows_move_the_leaf_cut_and_plan_together() {
    use crate::convert::search::{Found, follow_sizes};
    use openarchistudio_oas::formula::eval;
    let sizes_mm = [("A".into(), 950.), ("B".into(), 2220.)].into();
    let part = Part { signature: "DSYM".into(), sizes_mm, placeable: true, ..Part::default() };
    let entry = |path: &str| Entry { path: path.into(), part: Some(part.clone()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Screen.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let mut called = source::Scripts::default();
    called.by_role.insert("VLSC".into(), "parameters ac_span = a - 0.05, ac_rise = b - 0.02".into());
    called.by_role.insert(
        "3DSC".into(),
        "wallhole 4,1, 0,0,15, ac_span,0,15, ac_span,ac_rise,15, 0,ac_rise,15
        block ac_span, ac_rise, 0.04
        n=int(ac_rise*2)
        for i=1 to n
            block ac_span,0.06,0.01
            addy 0.3
        next i
        del n"
            .into(),
    );
    called.by_role.insert("2DSC".into(), "line2 0,0,ac_span,0".into());
    loaded.macros.borrow_mut().insert(("screen".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("1DSC".into(), "call 'Screen' parameters all".into());
    let sizes = [("a", "Width", 950.), ("b", "Height", 2220.)];
    let profile = [("ac_span", 900.), ("ac_rise", 2200.)];
    for (key, size) in sizes.map(|(key, _, size)| (key, size)).into_iter().chain(profile) {
        scripts.scalar(key, "length", size).unwrap();
    }
    let run = |trial| {
        let mut builder = Builder::new();
        builder.shared.on = true;
        builder.size_trial = trial;
        for (key, name, size) in sizes {
            builder.input(name, "length", json!(size)).unwrap();
            builder.vars.insert(key.into(), format!("({name} / 1000)"));
        }
        for (key, size) in profile {
            builder.vars.insert(key.into(), (size / 1000.).to_string());
        }
        let mut notes = Vec::new();
        let attempt = translate(&catalog, &loaded, &entry("Door.gsm"), &scripts, &mut builder, &mut notes, false).unwrap();
        assert_eq!(attempt.stopped, [false; 2], "{notes:?}");
        Found { builder, notes, attempt, held: BTreeSet::new() }
    };
    let fixed = run(false);
    assert_eq!(fixed.builder.data["forms"].as_array().unwrap().len(), 6);
    let result = follow_sizes(&|_, _| Ok(run(true)), fixed, &part);
    let b = &result.builder;
    let forms = b.data["forms"].as_array().unwrap();
    assert_eq!(forms.len(), 3, "{forms:?}");
    assert_eq!(forms[0]["cuts"], "host");
    for (width, height, count) in [(950., 2220., 4.), (1150., 2620., 5.)] {
        let mut values = BTreeMap::from([("Width".to_owned(), width), ("Height".to_owned(), height)]);
        for (name, formula) in b.shared.list.borrow().iter() {
            if let Ok(value) = eval(formula, &mut |k| values.get(k).copied().ok_or_else(String::new)) {
                values.insert(name.clone(), value);
            }
        }
        let number = |x: &Value| {
            x.as_f64().unwrap_or_else(|| eval(x.as_str().unwrap(), &mut |k| values.get(k).copied().ok_or_else(String::new)).unwrap())
        };
        for form in &forms[..2] {
            let points = form["profile"].as_array().unwrap();
            for (i, end) in [width - 50., height - 20.].into_iter().enumerate() {
                assert!(points.iter().any(|point| (number(&point[i]) - end).abs() < 1e-6));
            }
        }
        assert!((number(&b.data["symbols"][0]["line"][1][0]) - (width - 50.)).abs() < 1e-6);
        assert_eq!(number(&forms[2]["repeat"][0][0]), count);
    }
}

#[test]
fn opening_master_sizing_rules_belong_only_to_the_direct_parameters_all_call() {
    let read = |master: &str, selected: bool, mode| {
        let part = Part { signature: "DSYM".into(), placeable: true, ..Part::default() };
        let entry = |path: &str| Entry { path: path.into(), part: Some(part.clone()), ..Entry::default() };
        let catalog = Catalog { entries: vec![entry("Opening.gsm"), entry("Helper.gsm")], ..Catalog::default() };
        let loaded = Loaded::default();
        let mut provider = source::Scripts::default();
        provider.by_role.insert(
            "VLSC".into(),
            "parameters ac_inner = a - 0.1
            values 'a' range [0.4, 1.8]
            values 'b' range [1.2, 2.7]
            values 'extra' range [1, 10]
            lock all, 'a'
            hideparameter 'a'
            call 'Helper' parameters all"
                .into(),
        );
        let mut helper = source::Scripts::default();
        helper.by_role.insert("VLSC".into(), "values 'a' range [0.1, 0.2]\nlock 'a'".into());
        for (index, (key, script)) in [("opening", provider), ("helper", helper)].into_iter().enumerate() {
            loaded.macros.borrow_mut().insert((key.into(), String::new(), String::new()), (index, std::rc::Rc::new(script)));
        }
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), master.into());
        let mut b = Builder::new();
        b.opening = true;
        b.shared.on = true;
        for (key, name, size) in [("a", "Width", 900.), ("b", "Height", 2100.)] {
            scripts.scalar(key, "length", size).unwrap();
            b.input(name, "length", json!(size)).unwrap();
            b.vars.insert(key.into(), format!("({name} / 1000)"));
        }
        scripts.scalar("ac_inner", "length", 800.).unwrap();
        b.vars.insert("ac_inner".into(), "0.8".into());
        let caller = entry("Caller.gsm");
        let mut issues = Vec::new();
        let mut vars = b.vars.clone();
        b.size_trial = true;
        let mut ctx = Context::for_part(&catalog, &loaded, &mut issues, &caller, &scripts, &b);
        assert!(ctx.settle(&mut b, &caller, &scripts, &mut vars));
        b.vars.insert("ac_inner".into(), "0.8".into());
        b.size_trial = selected;
        let (lists, access) = lists::told(&catalog, &loaded, &caller, &scripts, &mut b, mode);
        let mut def = b.data.clone();
        access.apply(&b, &mut def, crate::convert::dimensions(&part), &mut issues);
        (lists, def["parameters"].take())
    };
    let all = "call 'Opening' parameters all";
    let (lists, inputs) = read(all, true, lists::Mode::Dialog);
    assert_eq!(lists, read(all, true, lists::Mode::Bounds).0);
    assert_eq!(lists["a"].range, Some([Some(0.4), Some(1.8)]));
    assert!(lists.contains_key("b") && !lists.contains_key("extra"));
    assert_eq!(inputs[0]["input"]["hidden"], "1");
    assert!(inputs[0]["input"]["locked"].is_null());
    assert_eq!(inputs[1]["input"]["locked"], "1");
    let (lists, inputs) = read("call 'Opening' parameters all, b=b", true, lists::Mode::Dialog);
    assert!(lists.contains_key("a") && !lists.contains_key("b"));
    assert!(inputs[1]["input"]["locked"].is_null());
    for (master, selected) in [(all, false), ("call 'Opening' parameters a=a, b=b", true)] {
        let (lists, inputs) = read(master, selected, lists::Mode::Dialog);
        assert!(lists.is_empty());
        assert!(inputs[0]["input"]["hidden"].is_null() && inputs[1]["input"]["locked"].is_null());
    }
}

#[test]
fn opening_master_keeps_the_custom_controls_that_supply_the_nominal_size() {
    let check = |width: f64| {
        let sizes_mm = [("A", width), ("B", 2200.)].map(|(name, mm)| (name.to_owned(), mm)).into();
        let part = Part { signature: "DSYM".into(), placeable: true, sizes_mm, ..Part::default() };
        let entry = Entry { path: "Custom.gsm".into(), part: Some(part), ..Entry::default() };
        let helper = Entry { path: "Profile.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let catalog = Catalog { entries: vec![helper], ..Catalog::default() };
        let loaded = Loaded::default();
        let mut called = source::Scripts::default();
        called.by_role.insert("VLSC".into(), "parameters a = span, b = rise, ac_clear = span - 0.1, ac_top = rise - 0.2".into());
        called.by_role.insert("3DSC".into(), "block ac_clear, ac_top, 0.06".into());
        loaded.macros.borrow_mut().insert(("profile".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), "call 'Profile' parameters all".into());
        let mut b = Builder::new();
        b.data["name"] = json!("Opening");
        b.size_trial = true;
        b.shared.on = true;
        let sizes = [("a", "Width", width), ("b", "Height", 2200.), ("span", "Input_span", 900.), ("rise", "Input_rise", 2200.)];
        for (key, name, size) in sizes {
            scripts.scalar(key, "length", size).unwrap();
            b.input(name, "length", json!(size)).unwrap();
            b.vars.insert(key.into(), format!("({name} / 1000)"));
        }
        for (key, size) in [("ac_clear", 800.), ("ac_top", 2000.)] {
            scripts.scalar(key, "length", size).unwrap();
            b.vars.insert(key.into(), (size / 1000.).to_string());
        }
        let mut issues = Vec::new();
        let attempt = translate(&catalog, &loaded, &entry, &scripts, &mut b, &mut issues, false).unwrap();
        assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
        let sources = std::mem::take(&mut b.size_sources);
        let mut def = b.finish().unwrap();
        crate::convert::geometry_inputs(&mut def, &attempt.depth);
        host::stand(&mut def, entry.part.as_ref().unwrap(), &attempt.depth, &BTreeSet::new(), sources).unwrap();
        let size = |name| def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap().clone();
        assert_eq!(size("Height")["formula"], "Input_rise");
        assert_eq!(size("Input_rise")["value"], 2200.);
        assert!(def["forms"].to_string().contains("Input_rise"));
        size("Width")
    };
    assert_eq!(check(900.)["formula"], "Input_span");
    // The part reports a different width. Do not equate its opening to the panel.
    assert_eq!(check(1000.)["value"], 1000.);
}

#[test]
fn plan_text_controls_a_movable_reference_keeps_its_absolute_and_relative_coordinates() {
    let entry = Entry {
        path: "Guide.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    for (name, mm) in [("originX", 150.), ("spanX", 250.), ("tipX", 400.), ("baseX", 500.)] {
        own.scalar(name, "length", mm).unwrap();
    }
    own.by_role.insert("2DSC".into(), "line2 tipX, spanX, originX, baseX".into());
    own.by_role.insert(
        "VLSC".into(),
        r#"if GLOB_MODPAR_NAME = "tipX" or GLOB_MODPAR_NAME = "originX" then
            spanX = tipX - originX
            parameters spanX = spanX
        else
            tipX = originX + spanX
            parameters tipX = tipX
        endif
        parameters baseX = originX + 0.35"#
            .into(),
    );
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    let inputs = def["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<BTreeSet<_>>();
    assert_eq!(inputs, ["Input_originx", "Input_spanx", "Input_tipx"].into(), "{def}");
    let line = &def["symbols"][0]["line"];
    assert!(line[0][0].as_str().unwrap().contains("Input_tipx"));
    assert!(line[1][1].as_str().unwrap().contains("Input_originx"));
}
#[test]
fn plan_points_a_projected_length_follows_the_edited_dimension_and_angle() {
    let entry = Entry {
        path: "Brace.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, sizes_mm: [("A".into(), 1200.)].into(), ..Part::default() }),
        ..Entry::default()
    };
    let convert = |hidden: bool, mm: f64, angle: &str| {
        let mut own = source::Scripts::default();
        for (name, kind, value) in [("a", "length", 1200.), ("run", "length", mm), ("pitch", "angle", 0.), ("retain", "yesno", 0.)] {
            own.scalar(name, kind, value).unwrap();
        }
        for name in ["run", "retain"] {
            own.titles.insert(name.into(), source::Title { hidden, ..Default::default() });
        }
        own.by_role.insert("VLSC".into(),format!("if glob_modpar_name='A' or glob_modpar_name='{angle}' or glob_modpar_name='tilt' then\nparameters run=a*cos(pitch)\nelse\nif not(retain) then parameters a=run/cos(pitch)\nendif"));
        own.by_role.insert("2DSC".into(), "line2 0,0,a,run".into());
        let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
        result.definition.unwrap()
    };
    let def = convert(true, 1200., "pitch");
    let end = &def["symbols"][0]["line"][1];
    assert!(end[0].as_str().unwrap().contains("if((Input_run)=(1200),(Width / 1000),"), "{end}");
    assert!(end[1].as_str().unwrap().contains("cos(Input_pitch)"));
    for def in [convert(false, 1200., "pitch"), convert(true, 1200., "other"), convert(true, 800., "pitch")] {
        let raw = &def["symbols"][0]["line"][1][1];
        assert!(!raw.as_str().unwrap().contains("cos(Input_pitch)"), "{raw}");
    }
}
