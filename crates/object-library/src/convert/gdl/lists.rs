//! What a part's parameter script lets its inputs be: `VALUES` lists them, with a word for each or none, or gives a range.
use super::*;

/// How many lists the script may give one input.
const MOST: usize = 64;
/// How many values the object's own list holds.
const ITEMS: usize = 256;

/// The values an input may take, in the units of the script.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::convert) struct List {
    /// Each value, with the word it is shown by, if any.
    pub items: Vec<(f64, String)>,
    pub range: Option<[Option<f64>; 2]>,
    /// Nominal dimensions are live. Expand metadata locals before the drawing's
    /// separate numbering takes over.
    pub expressions: [Option<String>; 2],
}

/// A list and where it holds. None where the input may be anything there, or it can't be told.
type Told = (Option<List>, Option<String>);

#[derive(Default)]
pub(super) struct Lists(BTreeMap<String, Vec<Told>>);

/// Conditional VALUES need not cover all inputs. Only use them as cases
/// to draw, never as limits on editing. This includes lists in macros.
#[derive(Clone, Default)]
pub(in crate::convert) struct LoopCases {
    pub(in crate::convert) tests: BTreeSet<String>,
    /// Explore a conditional polygon separately, after preserving the
    /// entire unrestricted loop prefix. A domain can only guard added bodies.
    pub(in crate::convert) try_contours: bool,
    pub(in crate::convert) needs_contours: bool,
    pub(in crate::convert) domains: BTreeSet<String>,
    /// Forms before the first operation that needs a restricted domain.
    pub(in crate::convert) before_contour: Option<usize>,
    choices: BTreeMap<String, BTreeSet<i64>>,
    /// Only counts already required by a visibility test on the added forms.
    pub(super) active: BTreeMap<String, u64>,
    pub(super) questions: usize,
    /// Optional switches absent from the model and plan before the loop.
    pub(in crate::convert) inactive: BTreeSet<String>,
    pub(in crate::convert) omitted: BTreeSet<String>,
}

pub(in crate::convert) fn loop_cases(
    catalog: &Catalog,
    loaded: &Loaded,
    entry: &Entry,
    scripts: &source::Scripts,
    b: &mut Builder,
) -> LoopCases {
    let mut cases = LoopCases::default();
    let mut issues = Vec::new();
    let mut context = Context { lists: Some(Lists::default()), ..Context::new(catalog, loaded, &mut issues) };
    let vars = b.vars.clone();
    context.settings(b, entry, scripts, &vars);
    let lists = context.lists.take().unwrap_or_default();
    for input in b.data["parameters"].as_array().into_iter().flatten().filter(|p| p["kind"] == "integer") {
        let Some(key) = input["name"].as_str() else { continue };
        let Some(own) = key.strip_prefix("Input_").and_then(|name| lists.0.get(name)) else { continue };
        let counts: BTreeSet<_> = own
            .iter()
            .filter_map(|(list, _)| list.as_ref())
            .flat_map(|list| &list.items)
            .filter(|(n, _)| n.fract() == 0. && (1. ..=64.).contains(n))
            .map(|(n, _)| *n as i64)
            .collect();
        if (2..=8).contains(&counts.len()) && input["value"].as_i64().is_some_and(|n| counts.contains(&n)) {
            cases.choices.insert(key.to_owned(), counts);
        }
    }
    cases
}

impl LoopCases {
    /// On a coordinate replay only, a disabled extra can stay out of the
    /// way of the rest of the model. Only accept that model if the switch
    /// can stay at the original value without removing an editable input.
    pub(super) fn omit(&mut self, test: &str) -> bool {
        if self.active.is_empty() || !self.inactive.contains(test) || self.omitted.len() >= 8 && !self.omitted.contains(test) {
            return false;
        }
        self.omitted.insert(test.to_owned());
        true
    }

    pub(super) fn choices(&mut self, shared: &Shared, name: &str) -> Option<BTreeSet<i64>> {
        let ends = self.choices.get(name)?.clone();
        let test = ends.iter().map(|n| format!("({name})=({n})")).reduce(|a, b| format!("or({a},{b})"))?;
        self.add(shared.keep(test).ok()?)?;
        self.active.insert(name.to_owned(), ends.iter().fold(0, |mask, n| mask | (1_u64 << (n - 1))));
        Some(ends)
    }

    pub(super) fn add(&mut self, test: String) -> Option<()> {
        if self.tests.len() >= 8 && !self.tests.contains(&test) {
            return None;
        }
        self.tests.insert(test);
        Some(())
    }
}

/// Where the word `range` stands in a list, outside its texts.
fn range_at(source: &str) -> Option<usize> {
    let mut quote = None;
    let mut before = ' ';
    for (at, c) in source.char_indices() {
        match quote {
            Some(open) if open == c => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'' | '\u{60}') => quote = Some(c),
            None if !before.is_alphanumeric() && before != '_' => {
                let word = source.get(at..at + 5).is_some_and(|word| word.eq_ignore_ascii_case("range"));
                if word && source[at + 5..].trim_start().starts_with(['[', '(']) {
                    return Some(at);
                }
            }
            None => {}
        }
        before = c;
    }
    None
}

/// The bounds of `[a, b)`, either end open or closed, and either without a number.
fn bounds(b: &Builder, source: &str) -> Option<List> {
    let inner = source.trim_start().strip_prefix(['[', '('])?;
    let mut depth = 0_usize;
    let mut comma = None;
    for (at, c) in inner.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            ')' | ']' => {
                let (low, high) = (&inner[..comma?], &inner[comma? + 1..at]);
                let mut fixed = [None; 2];
                let mut list = List::default();
                for (i, end) in [low, high].into_iter().enumerate() {
                    if end.trim().is_empty() {
                        continue;
                    }
                    let Ok(term) = expr::expr(b, end) else { continue };
                    if let Ok(value) = number(&term) {
                        fixed[i] = Some(value);
                    } else {
                        let mut expanded = String::new();
                        if access::expand(&b.shared.list.borrow(), &term, usize::MAX, 0, &mut expanded).is_ok()
                            && words(&expanded).any(|s| matches!(s, "Width" | "Height" | "Depth") || s.starts_with("Input_"))
                        {
                            list.expressions[i] = Some(expanded);
                        }
                    }
                }
                list.range = Some(fixed);
                return (fixed.iter().any(Option::is_some) || list.expressions.iter().any(Option::is_some)).then_some(list);
            }
            ',' if depth == 0 => comma = comma.or(Some(at)),
            _ => {}
        }
    }
    None
}

/// Keep a bound only if the translated object exposes all of its drivers
/// and it admits the placement at the sizes the drawing actually supplies.
pub(in crate::convert) fn dimension_bound(formula: &str, dimensions: &BTreeMap<String, f64>, field: &Value, low: bool) -> Option<String> {
    let own = field["name"].as_str()?;
    let now = field["value"].as_f64()?;
    if field["kind"] != "length" {
        return None;
    }
    use openarchistudio_oas::formula::{MAX_FORMULA, operands, parse, worked};
    // Evaluate the expression the editor receives. Native lengths are in
    // millimetres, including accessory sizes. A reference in an inactive
    // arm still needs a driver when a different placement selects it.
    let bound = format!("({formula})*1000");
    if bound.chars().count() > MAX_FORMULA {
        return None;
    }
    let tree = parse(&bound).ok()?;
    let mut names = Vec::new();
    operands(&tree, &mut names, false).ok()?;
    if names.is_empty() || names.iter().any(|name| name == own || !dimensions.contains_key(name)) {
        return None;
    }
    let value = worked(&bound, &tree, &mut |key| dimensions.get(key).copied().ok_or_else(String::new)).ok()?;
    (if low { now + 1e-6 >= value } else { now - 1e-6 <= value }).then_some(bound)
}

/// The name a list is for, and what follows it: a text, or a variable that has one.
fn named<'a>(b: &Builder, source: &'a str) -> Result<(String, &'a str)> {
    if let Some((name, rest)) = expr::quoted(source) {
        return Ok((name.to_lowercase(), rest));
    }
    let mut depth = 0_usize;
    let end = source.char_indices().find(|(_, c)| {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && !(c.is_alphanumeric() || matches!(c, '_' | ']' | '.'))
    });
    let (name, rest) = source.split_at(end.map_or(source.len(), |(at, _)| at));
    Ok((string(&expr::rhs(b, name)?)?.to_lowercase(), rest))
}

/// The values of one item of a list: those of an array named there, or the one it is.
fn each(b: &mut Builder, source: &str) -> Result<Vec<String>> {
    match cells::spread(b, source)? {
        Some(list) => Ok(list),
        None => Ok(vec![expr::rhs(b, source)?]),
    }
}

impl List {
    fn read(b: &mut Builder, rest: &str, words: bool) -> Result<Option<Self>> {
        let rest = rest.trim_start().trim_start_matches(',');
        let (items, range) = range_at(rest).map_or((rest, None), |at| (&rest[..at], Some(&rest[at + 5..])));
        let items = arguments_up_to(items.trim_end().trim_end_matches(','), 1024)?;
        if let Some(range) = range {
            return Ok(bounds(b, range).filter(|_| items.is_empty()));
        }
        let mut list = Self::default();
        let mut items = items.into_iter();
        while let Some(item) = items.next() {
            if item.trim().eq_ignore_ascii_case("custom") {
                return Ok(None);
            }
            let values = each(b, item)?;
            let words = if words { each(b, items.next().ok_or("a value without its word")?)? } else { Vec::new() };
            for (i, value) in values.iter().enumerate() {
                // A text, or a value that follows other inputs, can't be on the list.
                let Ok(value) = number(value) else { return Ok(None) };
                let word = words.get(i).and_then(|word| string(word).ok()).filter(|word| expr::settled(b, word)).unwrap_or_default();
                list.add(value, &source::line(&word));
            }
        }
        Ok(Some(list).filter(|list| (1..=ITEMS).contains(&list.items.len())))
    }

    fn add(&mut self, value: f64, word: &str) {
        match self.items.iter_mut().find(|(known, _)| *known == value) {
            Some((_, known)) if known.is_empty() => word.clone_into(known),
            Some(_) => {}
            None => self.items.push((value, word.to_owned())),
        }
    }

    /// What either of two lists has.
    fn or(mut self, other: Self) -> Option<Self> {
        match (self.range, other.range) {
            (Some([a, b]), Some([c, d])) => {
                self.range = Some([a.zip(c).map(|(a, c)| a.min(c)), b.zip(d).map(|(b, d)| b.max(d))]);
                for (expr, other) in self.expressions.iter_mut().zip(other.expressions) {
                    if *expr != other {
                        *expr = None;
                    }
                }
                Some(self).filter(|list| list.range != Some([None, None]) || list.expressions.iter().any(Option::is_some))
            }
            (None, None) => {
                for (value, word) in &other.items {
                    self.add(*value, word);
                }
                Some(self).filter(|list| list.items.len() <= ITEMS)
            }
            _ => None,
        }
    }
}

impl Lists {
    /// `VALUES "name" …`. In a macro too it is for the parameter of the part itself.
    pub(super) fn read(&mut self, b: &mut Builder, rest: &str, words: bool) -> Result<()> {
        let (name, rest) = named(b, rest)?;
        let list = List::read(b, rest, words).unwrap_or_default();
        let own = self.0.entry(name).or_default();
        if b.guard.is_none() {
            own.clear();
        }
        if own.len() < MOST {
            own.push((list, b.guard.clone()));
        } else {
            *own = vec![(None, None)];
        }
        Ok(())
    }

    /// What each input may be, whatever the others are.
    fn finish(self, b: &Builder) -> BTreeMap<String, List> {
        let one = |own: Vec<Told>| {
            settings::always(b, own.iter().map(|(_, test)| test.as_deref())).then_some(())?;
            let mut lists = own.into_iter().map(|(list, _)| list);
            let first = lists.next()??;
            lists.try_fold(first, |all, next| all.or(next?))
        };
        self.0.into_iter().filter_map(|(name, own)| Some((name, one(own)?))).collect()
    }
}

pub(in crate::convert) enum Mode {
    /// Initial VALUES without applying the chosen opening dimensions.
    Values,
    /// Recompute the final sizing rules, including delegated parameters.
    Bounds,
    /// Also collect UI controls for the selected drawing.
    Dialog,
    /// Read a library display panel against its combination's own values.
    Library,
}

/// The values the inputs of a part may take, as its parameter script tells them with the inputs `b` has.
pub(in crate::convert) fn told(
    catalog: &Catalog,
    loaded: &Loaded,
    entry: &Entry,
    scripts: &source::Scripts,
    b: &mut Builder,
    mode: Mode,
) -> (BTreeMap<String, List>, access::Access) {
    let sizing_rules = !matches!(mode, Mode::Values);
    let source = scripts.by_role.get("VLSC").map(|script| script.to_ascii_lowercase()).unwrap_or_default();
    let has_ui = |s: &source::Scripts| s.by_role.get("UISC").is_some_and(|script| !script.trim().is_empty());
    let ui = sizing_rules && has_ui(scripts);
    // A wrapper can delegate its views and its entire dialog from the
    // master. Only look for a panel already encountered reading this part.
    let delegated = sizing_rules
        && !ui
        && ["2DSC", "3DSC"].iter().all(|role| scripts.by_role.get(*role).is_none_or(|s| s.trim().is_empty()))
        && loaded.macros.borrow().values().any(|(_, called)| has_ui(called))
        && scripts.by_role.get("1DSC").is_some_and(|s| words(s).any(|w| w.eq_ignore_ascii_case("call")));
    let rules = source.contains("lock") || source.contains("hideparameter") || source.contains("call");
    let sizing = sizing_rules && b.size_trial && b.opening && host::delegates_sizes(scripts);
    if !rules && !ui && !delegated && !sizing && !source.contains("values") {
        return Default::default();
    }
    let mut issues = Vec::new();
    let mut vars = b.vars.clone();
    let mut inherited = None;
    // An opening may calculate a reserved dimension from A or B. Reuse
    // assignments verified against its table before collecting its bounds.
    if sizing_rules && b.opening && loaded.settled.borrow().as_ref().is_some_and(|s| s.iter().any(|name| name.starts_with("ac_"))) {
        let mut ctx = Context::for_part(catalog, loaded, &mut issues, entry, scripts, b);
        // Only a size replay retained by selection can contribute the
        // delegated settings. Share its symbolic pass with the dialog.
        if sizing {
            ctx.access.get_or_insert_default().delegated = true;
            ctx.lists = Some(Lists::default());
        }
        let mut settled = vars.clone();
        if ctx.settle(b, entry, scripts, &mut settled) {
            if sizing {
                let mut access = ctx.access.take().unwrap_or_default();
                let allowed = access.verified_rules();
                let mut lists = ctx.lists.take().unwrap_or_default().finish(b);
                lists.retain(|name, _| allowed.contains(name));
                inherited = Some((access, lists));
            }
            for (name, value) in settled.values {
                if name.starts_with("ac_") && scripts.fields.get(&name).is_some_and(|(kind, _)| *kind == "length") {
                    vars.insert(name, value);
                }
            }
        }
        b.vars.clone_from(&vars);
    }
    let mut context = Context {
        lists: Some(Lists::default()),
        access: rules.then(access::Access::default),
        ..Context::for_part(catalog, loaded, &mut issues, entry, scripts, b)
    };
    let lists = if let Some((access, lists)) = inherited {
        context.access = Some(access);
        context.lists = None;
        lists
    } else {
        if rules || source.contains("values") {
            context.settings(b, entry, scripts, &vars);
        }
        context.lists.take().map(|lists| lists.finish(b)).unwrap_or_default()
    };
    // The lists have already been settled. Each page and each selector
    // can rerun the entire dialog, so only visit them on the final pass.
    if matches!(mode, Mode::Dialog | Mode::Library) && (ui || delegated) {
        if matches!(mode, Mode::Library) && !delegated {
            context.access.get_or_insert_default().start_library();
        }
        context.read_dialog(b, entry, scripts, &vars, delegated, &lists);
    }
    (lists, context.access.unwrap_or_default())
}
