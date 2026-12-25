//! What a part's parameter script makes of its parameters. Archicad runs it whenever one of them changes, so a value it works
//! out from others follows them, and nobody types it in.
use super::*;

/// How often one value may be set.
const MOST: usize = 32;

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
            let value = expr::rhs(b, value).ok().filter(|value| !value.starts_with('"'));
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

impl Context<'_> {
    /// What the parameter script sets with the values `vars`. One that can't be read to its end has set what comes before that.
    pub(super) fn settings(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
    ) -> BTreeMap<String, String> {
        let marks = ["forms", "symbols"].map(|key| b.data[key].as_array().map_or(0, Vec::len));
        let own = (b.steps, b.size, b.needs.take(), b.unset.take(), self.projection.clone(), self.issues.len());
        let told = (self.seen.clone(), self.remaining, self.view_options_missing, self.uses_preview);
        b.vars.clone_from(vars);
        self.settings = Some(Settings::default());
        let origin = self.origins[0].clone();
        // What it stops at is no loss to the drawing.
        let _ = self.run(b, entry, scripts, "VLSC", origin);
        self.drawn(b, marks);
        (b.steps, b.size, self.projection) = (own.0, own.1, own.4);
        (b.needs, b.unset) = (own.2.into(), own.3.into());
        self.issues.truncate(own.5);
        (self.seen, self.remaining, self.view_options_missing, self.uses_preview) = told;
        b.guard = None;
        b.surface.clear();
        b.cuts.clear();
        b.groups = 0;
        b.shared.choice.take();
        self.settings.take().map(|set| set.finish(b, vars)).unwrap_or_default()
    }

    /// The `inputs` of a part, those its parameter script works out from others as their formulas. Each has to come to the value
    /// the part has.
    pub(super) fn settle(&mut self, b: &mut Builder, entry: &Entry, scripts: &source::Scripts, inputs: &mut Variables) {
        if scripts.by_role.get("VLSC").is_none_or(|script| script.trim().is_empty()) {
            return;
        }
        let Some(part) = &entry.part else { return };
        let same = self.loaded.settled.borrow().clone();
        let same = same.unwrap_or_else(|| {
            let mut fixed = inputs.clone();
            let number = |kind: &str, x: f64| if kind == "length" { x / 1000. } else { x };
            fixed.values.extend(scripts.fields.iter().map(|(name, &(kind, x))| (name.clone(), number(kind, x).to_string())));
            fixed.values.extend(part.sizes_mm.iter().map(|(name, mm)| (name.to_lowercase(), (mm / 1000.).to_string())));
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
        if same.is_empty() {
            return;
        }
        for (name, value) in self.settings(b, entry, scripts, inputs) {
            // One that is only kept in bounds is still typed in.
            if same.contains(&name) && !b.shared.reads(vec![&value]).contains(&format!("Input_{name}")) {
                inputs.insert(name, value);
            }
        }
    }
}

fn number_of(value: &str) -> Option<f64> {
    number(value).ok()
}
