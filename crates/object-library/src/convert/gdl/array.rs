//! A loop the inputs make as long as they like, each pass of which draws the same a step further on: a native array of what
//! one pass draws. The pass is read once with a name in place of its counter, so what it draws says how it moves.
use super::*;

mod profiles;
mod rows;
mod series;
mod tally;
pub(super) use series::Series;

/// Stands for the counter.
const COUNTER: &str = "Loop_Counter";
/// Stands for what the pass before this one left in a variable.
const LEFT: &str = "Loop_Left";
/// As many as `repeat` takes.
const MOST: &str = "256";

/// Locals are appended in dependency order. A later pass only needs to
/// classify names added since the last query for this marker. Each script
/// evaluation has its own table, including when a search retries a part.
#[derive(Default)]
pub(in crate::convert) struct LoopNames {
    seen: usize,
    names: std::rc::Rc<BTreeSet<String>>,
}

fn marked(shared: &Shared, mark: &str) -> std::rc::Rc<BTreeSet<String>> {
    let locals = shared.list.borrow();
    let mut cache = if mark == COUNTER { &shared.counter_names } else { &shared.carried_names }.borrow_mut();
    let LoopNames { seen, names } = &mut *cache;
    if names.is_empty() {
        std::rc::Rc::make_mut(names).insert(mark.to_owned());
    }
    for (name, formula) in &locals[*seen..] {
        if mentions(names, formula) {
            std::rc::Rc::make_mut(names).insert(name.clone());
        }
    }
    *seen = locals.len();
    names.clone()
}

fn mentions(marked: &BTreeSet<String>, formula: &str) -> bool {
    words(formula).any(|word| marked.contains(word))
}

/// What a formula comes to in each pass: so much for each step of the counter, and the rest.
struct Line {
    each: String,
    rest: String,
}

/// How a pass that is read differs from the next.
struct Pass<'a> {
    shared: &'a Shared,
    marked: std::rc::Rc<BTreeSet<String>>,
    first: i64,
    steps: std::cell::Cell<usize>,
}

impl Pass<'_> {
    fn moving(&self, formula: &str) -> bool {
        mentions(&self.marked, formula)
    }

    fn join(&self, a: &str, op: &str, b: &str) -> Option<String> {
        self.shared.keep(expr::combine(a, op, b).ok()?).ok()
    }

    /// None where a formula is no straight line in the counter.
    fn line(&self, formula: &str, depth: usize) -> Option<Line> {
        self.steps.set(self.steps.get() + 1);
        if depth > 64 || self.steps.get() > 65_536 {
            return None;
        }
        if !self.moving(formula) {
            return Some(Line { each: "0".into(), rest: formula.to_owned() });
        }
        if formula == COUNTER {
            return Some(Line { each: "1".into(), rest: "0".into() });
        }
        if let Some(inner) = algebra::inner(formula) {
            return self.line(inner, depth + 1);
        }
        let Some((a, op, b)) = algebra::sides(formula) else {
            let named = self.shared.formula(formula)?;
            return self.line(&named, depth + 1);
        };
        let (a, b) = (self.line(a, depth + 1)?, self.line(b, depth + 1)?);
        match op {
            "+" | "-" => Some(Line { each: self.join(&a.each, op, &b.each)?, rest: self.join(&a.rest, op, &b.rest)? }),
            "*" if b.each == "0" => Some(Line { each: self.join(&a.each, op, &b.rest)?, rest: self.join(&a.rest, op, &b.rest)? }),
            "*" if a.each == "0" => Some(Line { each: self.join(&a.rest, op, &b.each)?, rest: self.join(&a.rest, op, &b.rest)? }),
            "/" if b.each == "0" => Some(Line { each: self.join(&a.each, op, &b.rest)?, rest: self.join(&a.rest, op, &b.rest)? }),
            _ => None,
        }
    }

    /// `formula` in the pass whose counter is `at`.
    fn at(&self, formula: &str, at: &str) -> Option<String> {
        if !self.moving(formula) {
            return Some(formula.to_owned());
        }
        let line = self.line(formula, 0)?;
        self.join(&line.rest, "+", &self.join(&line.each, "*", at)?)
    }

    /// A constant choice can leave the variable untouched throughout the
    /// row or assign it anew every pass. Only one seeded variable may
    /// use this rule: all such variables share the same LEFT marker.
    fn last_assignment(&self, formula: &str, at: &str, was: &str, left: &BTreeSet<String>, single: bool) -> Option<String> {
        if !mentions(left, formula) {
            return self.at(formula, at);
        }
        if !single {
            return None;
        }
        let named = self.shared.formula(formula);
        let choice = named.as_deref().unwrap_or(formula).strip_prefix("if(")?.strip_suffix(')')?;
        let parts = arguments_up_to(choice, 3).ok()?;
        let &[test, yes, no] = parts.as_slice() else { return None };
        if self.moving(test) || mentions(left, test) {
            return None;
        }
        match (yes, no) {
            (LEFT, value) if !mentions(left, value) => Some(format!("if({test},{was},{})", self.at(value, at)?)),
            (value, LEFT) if !mentions(left, value) => Some(format!("if({test},{},{was})", self.at(value, at)?)),
            _ => None,
        }
    }

    /// Put a formula of the first pass in place, and tell how far the next one is from it.
    fn settle(&self, value: &mut Value) -> Option<String> {
        let Some(formula) = value.as_str() else { return Some("0".into()) };
        if !self.moving(formula) {
            return Some("0".into());
        }
        let line = self.line(formula, 0)?;
        *value = json!(self.join(&line.rest, "+", &self.join(&line.each, "*", &self.first.to_string())?)?);
        Some(line.each)
    }

    /// Every point under `node` moves by the same, and nothing else does.
    fn points(&self, node: &mut Value, by: &mut Option<[String; 2]>) -> Option<()> {
        match node {
            Value::Array(pair) if pair.len() == 2 && pair.iter().all(|v| v.is_string() || v.is_number()) => {
                let own = [self.settle(&mut pair[0])?, self.settle(&mut pair[1])?];
                let same = |a: &String, b: &String| algebra::together(a, -1., b) == Some(0.);
                match by {
                    Some(known) => (same(&known[0], &own[0]) && same(&known[1], &own[1])).then_some(()),
                    None => {
                        *by = Some(own);
                        Some(())
                    }
                }
            }
            Value::Array(nodes) => nodes.iter_mut().try_for_each(|node| self.points(node, by)),
            Value::Object(fields) => fields.values_mut().try_for_each(|node| self.points(node, by)),
            _ => self.still(node),
        }
    }

    fn still(&self, node: &Value) -> Option<()> {
        match node {
            Value::String(text) => (!self.moving(text)).then_some(()),
            Value::Array(nodes) => nodes.iter().try_for_each(|node| self.still(node)),
            Value::Object(fields) => fields.values().try_for_each(|node| self.still(node)),
            _ => Some(()),
        }
    }

    /// Three coordinates of the first pass, and how far the next ones are from them.
    fn place(&self, node: &mut Value) -> Option<[String; 3]> {
        let [x, y, z] = node.as_array_mut()?.as_mut_slice() else { return None };
        Some([self.settle(x)?, self.settle(y)?, self.settle(z)?])
    }

    /// Number the copies of a label without unrolling the loop. A counter-dependent
    /// field is local to this label. Give it a name of equal length so all rich
    /// text ranges stay at the same characters in the template.
    fn numbered(&self, label: &mut Value) -> Option<()> {
        let Some(value) = label["value"].as_str() else { return Some(()) };
        if !self.moving(value) {
            return Some(());
        }
        let mut rest = value;
        let mut output = String::new();
        let mut series = BTreeMap::new();
        while let Some((head, tail)) = rest.split_once('{') {
            let (field, after) = tail.split_once('}')?;
            let (key, _) = field.split_once(':').unwrap_or((field, ""));
            output.push_str(head);
            output.push('{');
            if self.moving(key) {
                let name = format!("Index_{}", key.strip_prefix("Value_")?);
                let line = self.line(key, 0)?;
                let first = self.join(&line.rest, "+", &self.join(&line.each, "*", &self.first.to_string())?)?;
                output.push_str(&name);
                series.insert(name, [first, line.each]);
            } else {
                output.push_str(key);
            }
            output.push_str(&field[key.len()..]);
            output.push('}');
            rest = after;
        }
        output.push_str(rest);
        if !series.is_empty() {
            label["value"] = json!(output);
            label["overrides"]["series"] = json!(series);
        }
        Some(())
    }

    /// Make `mark` the one of the first pass, and tell how far the next stands from it along x and y.
    fn shift(&self, mark: &mut Value) -> Option<[String; 2]> {
        let mut by = None;
        for (key, node) in mark.as_object_mut()? {
            match key.as_str() {
                "text" => {
                    self.numbered(node)?;
                    for (field, v) in node.as_object_mut()? {
                        if field == "at" {
                            self.points(v, &mut by)?;
                        } else {
                            self.still(v)?;
                        }
                    }
                }
                "line" | "arc" | "dot" | "fill" => self.points(node, &mut by)?,
                _ => self.still(node)?,
            }
        }
        Some(by.unwrap_or_else(|| ["0".into(), "0".into()]))
    }

    /// An array translates each copy's texture axes along with the solid.
    /// Accept a projection only if every defining point undergoes exactly
    /// that same translation after the texture's own coordinate transforms.
    fn projection(&self, map: &mut Value) -> Option<[String; 3]> {
        let points = map.get_mut("points")?.as_array_mut()?;
        let [first, rest @ ..] = points.as_mut_slice() else { return None };
        let mut by = self.place(first)?;
        for point in rest {
            let step = self.place(point)?;
            if !same_shift(&by, &step) {
                return None;
            }
        }
        for (key, node) in map.as_object_mut()? {
            match key.as_str() {
                "points" => {}
                "transforms" => {
                    for step in node.as_array_mut()?.iter_mut().rev() {
                        by = self.stepped(step, by)?;
                    }
                }
                _ => self.still(node)?,
            }
        }
        Some(by)
    }

    /// Make `form` the one of the first pass, and tell how far the next stands from it along x, y and z.
    fn travel(&self, form: &mut Value) -> Option<[String; 3]> {
        let [u, v, w] = match form["plane"].as_str() {
            Some("xy") => [0, 1, 2],
            Some("xz") => [0, 2, 1],
            Some("yz") => [1, 2, 0],
            _ => return None,
        };
        let turned = form.get("axis").is_some();
        let mut projection = None;
        let (mut points, mut limits, mut steps) = (None, [None, None], None::<&mut Vec<Value>>);
        for (key, node) in form.as_object_mut()? {
            match key.as_str() {
                "profile" | "sketch" | "holes" | "circle" | "top" | "axis" => self.points(node, &mut points)?,
                "from" if !turned => limits[0] = Some(self.settle(node)?),
                "to" if !turned => limits[1] = Some(self.settle(node)?),
                "transforms" => steps = node.as_array_mut(),
                "texture_map" if node.get("points").is_some() => projection = Some(self.projection(node)?),
                _ => self.still(node)?,
            }
        }
        let along = match limits {
            [Some(a), Some(b)] if algebra::together(&a, -1., &b) != Some(0.) => return None,
            [a, b] => a.or(b).unwrap_or_else(|| "0".into()),
        };
        let [across, up] = points.unwrap_or_else(|| ["0".into(), "0".into()]);
        let mut by = [(); 3].map(|()| "0".to_owned());
        (by[u], by[v], by[w]) = (across, up, along);
        for step in steps.into_iter().flatten().rev() {
            by = self.stepped(step, by)?;
        }
        if projection.is_some_and(|step| !same_shift(&step, &by)) {
            return None;
        }
        Some(by)
    }

    /// How far apart a step puts what stands `by` apart before it. The pivot of each pass may move too.
    fn stepped(&self, step: &mut Value, by: [String; 3]) -> Option<[String; 3]> {
        let (kind, node) = step.as_object_mut()?.iter_mut().next()?;
        if kind == "move" {
            let own = self.place(node)?;
            return self.each(|k| self.join(&by[k], "+", &own[k]));
        }
        let pivot = self.place(node.get_mut("origin")?)?;
        self.still(node)?;
        let from = self.each(|k| self.join(&by[k], "-", &pivot[k]))?;
        if from.iter().all(|x| algebra::together(x, 1., "0") == Some(0.)) {
            return Some(by);
        }
        let axis: [f64; 3] = serde_json::from_value(node["axis"].clone()).ok()?;
        let length = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
        let k = axis.map(|x| x / length);
        let own = |i: usize, j: usize| k[i] * k[j];
        let same = |i: usize, j: usize| f64::from(u8::from(i == j));
        let part = |by: f64, of: &str| self.join(&by.to_string(), "*", of);
        let matrix = |i: usize, j: usize| -> Option<String> {
            if kind == "scale" {
                let by = self.join(node["by"].as_str()?, "-", "1")?;
                return self.join(&same(i, j).to_string(), "+", &part(own(i, j), &by)?);
            }
            let degrees = node.get("degrees")?.as_str()?;
            let wave = |name: &str, f: fn(f64) -> f64| {
                number(degrees).map_or_else(|_| format!("{name}({degrees})"), |x| f(x.to_radians()).to_string())
            };
            let cross = [[0., -k[2], k[1]], [k[2], 0., -k[0]], [-k[1], k[0], 0.]][i][j];
            let cosine = part(same(i, j) - own(i, j), &wave("cos", f64::cos))?;
            self.join(&self.join(&own(i, j).to_string(), "+", &cosine)?, "+", &part(cross, &wave("sin", f64::sin))?)
        };
        self.each(|i| {
            let row = (0..3).try_fold("0".to_owned(), |sum, j| self.join(&sum, "+", &self.join(&matrix(i, j)?, "*", &from[j])?))?;
            self.join(&pivot[i], "+", &row)
        })
    }

    fn each(&self, one: impl Fn(usize) -> Option<String>) -> Option<[String; 3]> {
        Some([one(0)?, one(1)?, one(2)?])
    }
}

fn same_shift(a: &[String; 3], b: &[String; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y || algebra::together(x, -1., y) == Some(0.))
}

/// Where a script stands before it tries something.
struct Start {
    state: flow::State,
    layers: Vec<flow::Changes>,
    guard: Option<String>,
    size: usize,
    needs: Vec<selection::Need>,
    choice: Option<Replay>,
    counts: [usize; 2],
}

impl Start {
    fn of(b: &Builder, scope: &flow::Scope<'_>) -> Self {
        Self {
            state: scope.state(b),
            layers: b.vars.branches.clone(),
            guard: b.guard.clone(),
            size: b.size,
            needs: b.needs.borrow().clone(),
            choice: b.shared.choice.borrow().clone(),
            counts: DRAWN.map(|key| b.data[key].as_array().map_or(0, Vec::len)),
        }
    }

    /// Stand there again, and take what was drawn since out of the object.
    fn back(self, b: &mut Builder, scope: &mut flow::Scope<'_>) -> [Vec<Value>; 2] {
        scope.restore(b, self.state);
        (b.vars.branches, b.guard, b.size) = (self.layers, self.guard, self.size);
        b.needs.replace(self.needs);
        b.shared.choice.replace(self.choice);
        let mut drawn = [Vec::new(), Vec::new()];
        for ((key, count), drawn) in DRAWN.into_iter().zip(self.counts).zip(&mut drawn) {
            *drawn = b.data[key].as_array_mut().map(|all| all.split_off(count.min(all.len()))).unwrap_or_default();
        }
        drawn
    }
}

/// What one pass of a loop leaves.
struct Left {
    changes: flow::Changes,
    closed: bool,
    /// Forms first.
    drawn: [Vec<Value>; 2],
}

/// The visibility of a rigidly translated rectangle must not depend on the
/// loop index. Remove the common displacement only if both sides have the
/// same affine slope. Otherwise the ordinary array checks still apply.
pub(super) fn stationary_span(b: &Builder, a: &str, c: &str) -> Option<(String, String)> {
    if !b.in_pass {
        return None;
    }
    let pass = Pass { shared: &b.shared, marked: marked(&b.shared, COUNTER), first: 0, steps: Default::default() };
    if !pass.moving(a) && !pass.moving(c) {
        return None;
    }
    let (a, c) = (pass.line(a, 0)?, pass.line(c, 0)?);
    (algebra::together(&a.each, -1., &c.each) == Some(0.)).then_some((a.rest, c.rest))
}

/// What a pass draws, by its lists.
const DRAWN: [&str; 2] = ["forms", "symbols"];

fn shift(line: &str) -> Option<(usize, &str)> {
    let (op, distance) = line.split_once(char::is_whitespace)?;
    let axis = match op.to_ascii_lowercase().as_str() {
        "addx" => 0,
        "addy" => 1,
        "addz" => 2,
        _ => return None,
    };
    Some((axis, distance.trim()))
}

/// A pitch can be the sum of a pane and a gap. Each operand has
/// to be independent of the counter and unchanged after the pass.
fn pitch(b: &Builder, distance: &str, var: &str) -> Option<String> {
    let term = |name: &str| {
        let name = name.trim();
        if name == var { None } else { b.vars.get(name).cloned().or_else(|| number(name).ok().map(|_| name.to_owned())) }
    };
    term(distance).or_else(|| {
        let (a, c) = distance.split_once('+')?;
        expr::combine(&term(a)?, "+", &term(c)?).ok()
    })
}

fn advance(b: &Builder, scope: &flow::Scope<'_>, axis: usize, index: &str, step: &str, last: &str) -> Result<Option<Frame>> {
    let amount = mm(&expr::combine(index, "*", step)?);
    let mut delta = ["0"; 3];
    delta[axis] = &amount;
    let mut frame = scope.offsets.last().cloned().ok_or("coordinate stack")?;
    frame.at = frame.point(delta[0], delta[1], delta[2]);
    if frame.at.iter().any(|s| s.len() > 900) {
        return Ok(None);
    }
    // DEL exposes this frame again. Use the same named origin as
    // each_path, so that a long spacing formula still compares equal.
    let prior = b.counts.as_ref().map(|_| frame.at.clone());
    frame.share(&b.shared)?;
    // A computed origin can hide the dependencies of an entire row.
    // While selecting a placed opening's controls, let the ordinary
    // loop request its count first. A full replay can release it again.
    if let Some(counts) = &b.counts
        && prior.as_ref() != Some(&frame.at)
        && counts.defer(b, last)
    {
        return Ok(None);
    }
    Ok(Some(frame))
}

/// Copies stand in object axes, after the seed's own transforms. A move
/// changes all their origins equally. Only the linear part acts on a step.
fn oriented(shared: &Shared, frame: &Frame, mut step: [String; 3]) -> Result<[String; 3]> {
    if !frame.transforms.is_empty() {
        let pass = Pass { shared, marked: Default::default(), first: 0, steps: Default::default() };
        for mut transform in frame.transforms.iter().rev().cloned() {
            step = pass.stepped(&mut transform, step).ok_or("unsupported array transform")?;
        }
    }
    Ok(step)
}

/// A GROUP was drawn in its own axes. Rebase each of its array steps
/// independently, without applying the seed's transforms a second time.
pub(super) fn place_rows(shared: &Shared, frame: &Frame, form: &mut Value) -> Result<()> {
    let Some(rows) = form.get_mut("repeat") else { return Ok(()) };
    let mut basis = frame.clone();
    basis.at = std::array::from_fn(|_| "0".into());
    for row in rows.as_array_mut().ok_or("array rows")? {
        let [_, x, y, z] = row.as_array_mut().ok_or("array row")?.as_mut_slice() else { return Err("array row".into()) };
        let step = basis.point(x.as_str().ok_or("array step")?, y.as_str().ok_or("array step")?, z.as_str().ok_or("array step")?);
        [*x, *y, *z] = oriented(shared, frame, step)?.map(Value::String);
    }
    Ok(())
}

/// A row of n dividers can have n + 1 panes. DEL may also discard frames
/// from before the row. Compare the names, even if two inputs agree now.
fn count_offset(text: &str) -> Option<(&str, usize)> {
    let (name, more) = text.split_once('+').unwrap_or((text, "0"));
    Some((name.trim(), more.trim().parse::<u8>().ok()?.into()))
}

/// An independent row whose only persistent effects are its counter and
/// the fixed number of earlier coordinate systems removed at the end.
struct Row {
    count: String,
    extra: usize,
    step: [String; 3],
    before: bool,
    /// The local slope shared by an inclined end and this row, if known.
    incline: Option<String>,
}

/// A row of gaps has fewer members than the reference row. A negative
/// DEL would have different semantics, so require a lower bound as well as
/// the exact same subtraction on FOR and DEL.
fn row_pop(b: &Builder, limit: &str, pop: &str) -> Option<usize> {
    if let Some((name, skip)) = limit.split_once('-') {
        let (reset, removed) = pop.split_once('-')?;
        let name = name.trim().to_ascii_lowercase();
        let n = skip.trim().parse::<u8>().ok()?;
        if !expr::identifier(&name) || !reset.trim().eq_ignore_ascii_case(&name) || removed.trim().parse::<u8>().ok()? != n {
            return None;
        }
        let bound = b.vars.get(&name)?;
        let formula = b.shared.formula(bound);
        let source = formula.as_deref().unwrap_or(bound);
        let enough = |arg: &str| number(arg).is_ok_and(|x| x >= f64::from(n));
        if enough(source) {
            return Some(0);
        }
        let args = source.strip_prefix("max(")?.strip_suffix(')')?;
        return arguments(args).ok()?.into_iter().any(enough).then_some(0);
    }
    let (bound, added) = count_offset(limit)?;
    let (name, removed) = count_offset(pop)?;
    if !expr::identifier(bound) || !name.eq_ignore_ascii_case(bound) {
        return None;
    }
    removed.checked_sub(added)
}

fn pitch_components(line: &str) -> Option<[&str; 3]> {
    if let Some((axis, pitch)) = shift(line) {
        let mut step = ["0"; 3];
        step[axis] = pitch;
        return Some(step);
    }
    let (op, values) = line.split_once(char::is_whitespace)?;
    if !op.eq_ignore_ascii_case("add") {
        return None;
    }
    arguments(values.trim()).ok()?.try_into().ok()
}

fn step_value(b: &Builder, s: &str) -> Option<String> {
    // Loop-invariant arithmetic only. An operand that takes values from
    // the queue or asks the host must remain inside the loop.
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || c.is_whitespace() || "_+-*/.()".contains(c)) {
        return None;
    }
    for (i, _) in s.match_indices('(') {
        let name = s[..i].trim_end().rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?;
        if !matches!(name.to_ascii_lowercase().as_str(), "" | "tan" | "sin" | "cos") {
            return None;
        }
    }
    Some(mm(&expr::expr(b, s).ok()?))
}

fn compact(text: &str) -> String {
    text.split_whitespace().collect::<String>().to_ascii_lowercase()
}

/// An end at 90 - alpha in the local XZ plane has dz = dx tan(alpha).
/// A translation along that plane leaves the clipping half-space fixed.
fn incline([x, _, z]: [&str; 3]) -> Option<String> {
    let x = compact(x);
    let z = compact(z);
    let (left, right) = z.rsplit_once("*tan(")?;
    if !(left == format!("({x})") || left == x && (expr::identifier(&x) || number(&x).is_ok())) {
        return None;
    }
    let angle = right.strip_suffix(')')?;
    (expr::identifier(angle) || number(angle).is_ok()).then(|| angle.to_owned())
}

fn shared_ends(body: &flow::Lines, rows: &[(String, Row)], seed: &Value, ends: &[Value]) -> bool {
    let Some(group) = seed["group"].as_str() else { return false };
    if ends.len() > 2
        || ends.iter().any(|e| e["void"] != true || e["cuts"] != "forms" || e["reach"].is_null() || e["cut_groups"] != json!([group]))
    {
        return false;
    }
    // A balanced stack alone cannot prove that the local XZ plane at
    // the cone is the one in which each row was specified.
    let drawing = match body {
        [(_, line)] => line,
        [prefix @ .., (_, line), (_, pop)]
            if prefix.iter().all(|(_, s)| pitch_components(s).is_some())
                && pop
                    .split_once(char::is_whitespace)
                    .is_some_and(|(op, n)| op.eq_ignore_ascii_case("del") && n.trim().parse::<usize>() == Ok(prefix.len())) =>
        {
            line
        }
        _ => return false,
    };
    let Some((op, args)) = drawing.split_once(char::is_whitespace) else { return false };
    if !op.eq_ignore_ascii_case("cone") {
        return false;
    }
    let Ok(args) = arguments(args.trim()) else { return false };
    let [_, _, _, low, high] = args.as_slice() else { return false };
    [low, high].into_iter().all(|angle| {
        if number(angle.trim()) == Ok(90.) {
            return true;
        }
        let angle = compact(angle);
        let Some((square, tilt)) = angle.split_once('-') else { return false };
        number(square) == Ok(90.) && rows.iter().all(|(_, r)| r.incline.as_deref() == Some(tilt))
    })
}

/// The inner pass uses the basis after the row's local prefix. Only
/// translations and fixed quarter-turns leave its deferred steps alone.
fn inner_basis(frame: &Frame, prefix: &flow::Lines) -> Option<Frame> {
    let mut frame = frame.clone();
    for (_, line) in prefix {
        let (op, args) = line.split_once(char::is_whitespace)?;
        let op = op.to_ascii_lowercase();
        match op.as_str() {
            "add" | "addx" | "addy" | "addz" => {}
            "rotx" | "roty" | "rotz" if number(args.trim()).ok()?.rem_euclid(90.) == 0. => {
                frame.transform(&op, &[args.trim().to_owned()]).ok()?;
            }
            _ => return None,
        }
    }
    Some(frame)
}

impl Row {
    fn read<'a>(b: &Builder, frame: &Frame, limit: &str, body: &'a flow::Lines, reset: &str) -> Option<(Self, &'a flow::Lines)> {
        let before = !body.last().is_some_and(|(_, line)| pitch_components(line).is_some());
        let ((_, advance), rest) = if before { body.split_first()? } else { body.split_last()? };
        let raw = pitch_components(advance)?;
        let (op, pop) = reset.split_once(char::is_whitespace)?;
        if !op.eq_ignore_ascii_case("del") {
            return None;
        }
        let extra = row_pop(b, limit, pop)?;
        let count = expr::expr(b, limit).ok()?;
        if !cells::integral(b, &count) || number(&count).is_ok_and(|n| n < 0.) {
            return None;
        }
        let [x, y, z] = raw.map(|v| step_value(b, v));
        let local = [x?, y?, z?];
        let mut axes = frame.clone();
        axes.at = std::array::from_fn(|_| "0".into());
        let step = axes.point(&local[0], &local[1], &local[2]);
        Some((Self { count, extra, step, before, incline: incline(raw) }, rest))
    }
}

impl Context<'_> {
    /// One pass with `seeds` for what it finds in the variables; everything is as it was afterwards.
    fn pass(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        seeds: BTreeMap<String, String>,
        (depth, n): (u8, &mut usize),
    ) -> Result<Option<Left>> {
        let (start, kept) = (Start::of(b, scope), scope.kept());
        let clean = scope.first_form == start.counts[0];
        b.vars.branches.push(flow::Changes::new());
        for (name, value) in seeds {
            b.vars.insert(name, value);
        }
        let line = *n;
        let outer = std::mem::replace(&mut b.in_pass, true);
        let exit = self.block(b, scope, body, depth, n);
        b.in_pass = outer;
        *n = line;
        let ended = exit.as_ref().is_ok_and(flow::Exit::runs) && scope.kept() == kept && b.vars.branches.len() == start.layers.len() + 1;
        let changes = if ended { b.vars.finish_branch()? } else { flow::Changes::new() };
        // Back at its variables, a pass that ends stands where it began.
        // BODY advances the boundary after which a COOR may reach back.
        // A pass starting and ending at such a boundary leaves no open
        // forms in either state, even when the absolute counts differ.
        // A structural preview must still ask for the loop count. Folding
        // BODY here can hide that control until a later condition fixes
        // many unrelated dimensions. Accept the repetition on full replay.
        let closed = b.shape.is_none() && clean && scope.first_form > start.counts[0] && scope.first_form == mapping::count(b);
        if closed {
            scope.first_form = start.counts[0];
        }
        let same = ended && scope.state(b) == start.state;
        if scope.kept() != kept {
            return Err("loop state change".into());
        }
        let drawn = start.back(b, scope);
        Ok(same.then_some(Left { changes, drawn, closed }))
    }

    /// Draw a loop that begins with one of a few numbers, `first`, and goes on up to what the inputs make of `last`. False where no
    /// array says what it draws, and then nothing is changed.
    pub(super) fn repeated(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        (var, (first, starts), last): (&str, (&str, &BTreeSet<i64>), &str),
        (depth, n): (u8, &mut usize),
    ) -> Result<bool> {
        let (Some(&low), Some(&high)) = (starts.first(), starts.last()) else { return Ok(false) };
        let start = Start::of(b, scope);
        // Up to the last of them each pass is one of its own, there for the inputs that begin before it.
        for k in low..high {
            let begun = expr::combine(first, "<=", &k.to_string())?;
            let test = b.shared.answered(b.shared.keep(expr::combine(&begun, "and", &expr::combine(last, ">=", &k.to_string())?)?)?);
            b.vars.insert(var.to_owned(), k.to_string());
            let line = *n;
            let exit = self.branch(b, scope, &test, [body, &[]], depth, n)?;
            *n = line;
            if !exit.runs() {
                start.back(b, scope);
                return Ok(false);
            }
        }
        let done = self.array(b, scope, body, (var, high, last), (depth, n), true)?;
        if !done {
            start.back(b, scope);
        } else if low < high {
            let after = b.shared.keep(format!("max((rounddown({last}))+(1),{first})"))?;
            b.vars.insert(var.to_owned(), after);
        }
        Ok(done)
    }

    /// A loop may advance the local origin once per pass, then pop all those
    /// translations together just after NEXT. The first piece starts at the
    /// original position if the shift follows it, one step on otherwise.
    /// No state from an unbalanced or non-uniform pass may escape.
    pub(super) fn advancing(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        reset: &str,
        (var, limit, last): (&str, &str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        if scope.role == "3DSC"
            && !scope.in_master
            && (2..=32).contains(&body.len())
            && (body.len() > 2
                || body.iter().any(|(_, line)| line.split_whitespace().next().is_some_and(|op| op.eq_ignore_ascii_case("add")))
                || body.iter().any(|(_, line)| shift(line).is_some_and(|(_, pitch)| pitch.contains(['(', '/', '*'])))
                || cases::settled(&b.shared, &b.guard, &expr::combine(last, ">", "0")?) != Some(1.))
            && self.grid(b, scope, body, reset, (var, limit), (position.0, position.1))?
        {
            return Ok(true);
        }
        let Some(((_, first), rest)) = body.split_first() else { return Ok(false) };
        let ((axis, distance), rest, index) = if let Some(step) = shift(first) {
            (step, rest, COUNTER.to_owned())
        } else {
            // Before a trailing shift the first pass has no extra frame to
            // pop. Only a drawing primitive can stand in for that pass.
            let [(_, end)] = rest else { return Ok(false) };
            let Some(step) = shift(end) else { return Ok(false) };
            let op = first.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
            if !matches!(op.as_str(), "block" | "prism" | "prism_" | "sprism_" | "cylind") {
                return Ok(false);
            }
            (step, &body[..1], expr::combine(COUNTER, "-", "1")?)
        };
        let (distance, limit) = (distance.trim().to_lowercase(), limit.trim().to_lowercase());
        let Some((_, pop)) = reset.split_once(char::is_whitespace).filter(|(op, _)| op.eq_ignore_ascii_case("del")) else {
            return Ok(false);
        };
        // Require the very same integer count, optionally with a fixed
        // number of preceding frames. Neither it nor the step may change.
        let Some((bound, added)) = count_offset(&limit) else { return Ok(false) };
        let Some((count, removed)) = count_offset(pop) else { return Ok(false) };
        let Some(extra) = removed.checked_sub(added) else { return Ok(false) };
        let Some(original) = b.vars.get(bound).cloned() else { return Ok(false) };
        if !count.eq_ignore_ascii_case(bound)
            || extra >= scope.offsets.len()
            || scope.offsets.len() >= 128
            || bound == var
            || (added == 0 && original != last)
            || (added != 0 && !expr::identifier(bound))
            || cells::nearest(b, last)? != last
            || cases::settled(&b.shared, &b.guard, &expr::combine(last, ">", "0")?) != Some(1.)
        {
            return Ok(false);
        }
        let Some(step) = pitch(b, &distance, var) else { return Ok(false) };
        let Some(frame) = advance(b, scope, axis, &index, &step, last)? else { return Ok(false) };
        let start = Start::of(b, scope);
        b.step()?;
        scope.offsets.push(frame);
        let result = self.array(b, scope, rest, (var, 1, last), position, true);
        if !matches!(result, Ok(true)) || pitch(b, &distance, var).as_ref() != Some(&step) || b.vars.get(bound) != Some(&original) {
            start.back(b, scope);
            return result.map(|_| false);
        }
        b.step()?;
        scope.offsets.truncate(scope.offsets.len() - 1 - extra);
        Ok(true)
    }

    /// Two independent FOR loops can advance along different local axes.
    /// Emit their Cartesian product with the inner index varying fastest.
    /// Also handle a single row whose count can fall to zero.
    fn grid(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        reset: &str,
        (var, limit): (&str, &str),
        position: (u8, &mut usize),
    ) -> Result<bool> {
        let frame = scope.offsets.last().ok_or("coordinate stack")?;
        let Some((outer, rest)) = Row::read(b, frame, limit, body, reset) else { return Ok(false) };
        if outer.extra >= scope.offsets.len() || scope.offsets.len() >= 128 || !expr::identifier(var) {
            return Ok(false);
        }
        let mut rows = Vec::new();
        let mut seeds = BTreeMap::from([(var.to_owned(), "1".to_owned())]);
        let split =
            rest.iter().position(|(_, line)| line.split_whitespace().next().is_some_and(|op| op.eq_ignore_ascii_case("for"))).unwrap_or(0);
        let (prefix, nested) = rest.split_at(split);
        let mut shifted = Vec::new();
        let primitive = match nested {
            [(_, header), inner_body @ .., (_, next), (line, pop)]
                if header.split_whitespace().next().is_some_and(|op| op.eq_ignore_ascii_case("for")) =>
            {
                let inner = flow::Header::parse(header)?;
                let name = &inner.variable;
                if inner.start != "1"
                    || inner.step != "1"
                    || name == var
                    || !expr::identifier(name)
                    || roles::is_global(name)
                    || !next
                        .split_once(char::is_whitespace)
                        .is_some_and(|(op, index)| op.eq_ignore_ascii_case("next") && index.trim().eq_ignore_ascii_case(name))
                {
                    return Ok(false);
                }
                let Some(basis) = inner_basis(frame, prefix) else { return Ok(false) };
                let Some((row, drawing)) = Row::read(b, &basis, &inner.stop, inner_body, pop) else { return Ok(false) };
                // The inner DEL pops the prefix together with the advances.
                if row.extra != prefix.len() {
                    return Ok(false);
                }
                seeds.insert(name.clone(), "1".into());
                rows.push((name.clone(), row));
                if prefix.is_empty() {
                    drawing
                } else {
                    shifted.extend_from_slice(prefix);
                    shifted.extend_from_slice(drawing);
                    shifted.push((*line, format!("del {}", prefix.len())));
                    shifted.as_slice()
                }
            }
            _ => rest,
        };
        // An advance changes NTR. A pass cannot stand in for all the
        // others if it reads its counter or consumes values from the queue.
        let reads_counter = |s: &str| {
            words(s).any(|word| {
                let name = word.to_lowercase();
                matches!(name.as_str(), "ntr" | "get" | "use" | "nsp") || seeds.contains_key(&name)
            })
        };
        if primitive.is_empty()
            || reads_counter(limit)
            || primitive
                .iter()
                .any(|(_, line)| matches!(line.split_whitespace().next().unwrap_or_default().to_ascii_lowercase().as_str(), "for" | "next"))
            || body.iter().any(|(_, line)| match line.split_whitespace().next().unwrap_or_default().to_ascii_lowercase().as_str() {
                "for" => line.split_once('=').is_none_or(|(_, right)| reads_counter(right)),
                "next" => false,
                "block" | "prism" | "prism_" | "sprism_" | "cylind" | "cone" | "rotx" | "roty" | "rotz" | "add" | "addx" | "addy"
                | "addz" | "del" | "if" | "else" | "endif" | "lin_" => reads_counter(line),
                _ => true,
            })
        {
            return Ok(false);
        }
        // A leading step displaces the seed as well as each subsequent
        // copy. Any transforms inside the seed must balance on every path.
        let mut origin = frame.clone();
        for row in std::iter::once(&outer).chain(rows.iter().map(|(_, row)| row)).filter(|r| r.before) {
            for (p, step) in origin.at.iter_mut().zip(&row.step) {
                *p = expr::combine(p, "+", step)?;
            }
        }
        // When looking for a placed opening's controls, a named origin
        // can hide the row's dependencies. Let the ordinary FOR request
        // the count first, just as advance() does for a single row.
        let prior = b.counts.as_ref().map(|_| origin.at.clone());
        origin.share(&b.shared)?;
        if let Some(counts) = &b.counts
            && prior.as_ref() != Some(&origin.at)
            && counts.defer(b, &outer.count)
        {
            return Ok(false);
        }
        scope.offsets.push(origin);
        let pass = self.pass(b, scope, primitive, seeds.clone(), position);
        scope.offsets.pop();
        let Some(pass) = pass? else { return Ok(false) };
        let [mut forms, symbols] = pass.drawn;
        if pass.closed || !symbols.is_empty() || forms.is_empty() || pass.changes.keys().any(|name| !seeds.contains_key(name)) {
            return Ok(false);
        }
        let mut form = forms.remove(0);
        if form.get("void").is_some() || form.get("repeat").is_some() {
            return Ok(false);
        }
        let keep = |s| b.shared.keep(s);
        let extra = outer.extra;
        let runs = keep(expr::combine(&outer.count, ">", "0")?)?;
        rows.push((var.to_owned(), outer));
        if !forms.is_empty() && !shared_ends(primitive, &rows, &form, &forms) {
            return Ok(false);
        }
        let mut visible = form["visible"].as_str().map(str::to_owned);
        let mut repeat = Vec::new();
        for (name, row) in rows {
            let test = keep(expr::combine(&row.count, ">", "0")?)?;
            visible = flow::both(&b.shared, &visible, &Some(test.clone()))?;
            let mut after = keep(format!("if({test},({})+(1),1)", row.count))?;
            if name != var {
                let was = b.vars.get(&name).map_or("0", String::as_str);
                after = keep(format!("if({runs},{after},{was})"))?;
            }
            b.vars.insert(name, after);
            let mut axis = vec![keep(format!("max(1,{})", row.count))?];
            let frame = scope.offsets.last().ok_or("coordinate stack")?;
            for step in oriented(&b.shared, frame, row.step)? {
                axis.push(keep(step)?);
            }
            repeat.push(axis);
        }
        for end in &mut forms {
            let guard = end["visible"].as_str().map(str::to_owned);
            end["visible"] = json!(flow::both(&b.shared, &guard, &visible)?);
        }
        form["visible"] = json!(visible);
        form["repeat"] = json!(repeat);
        let guard = b.guard.take();
        let result = std::iter::once(form).chain(forms).try_for_each(|shape| {
            b.step()?;
            b.push("forms", shape)
        });
        b.guard = guard;
        result?;
        scope.offsets.truncate(scope.offsets.len() - extra);
        Ok(true)
    }

    /// Draw a loop from `first` up to what the inputs make of `last`, or say that it is no array.
    fn array(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        (var, first, last): (&str, i64, &str),
        (depth, n): (u8, &mut usize),
        clip: bool,
    ) -> Result<bool> {
        // One loop inside another is for the inputs to say.
        if b.vars.values.values().any(|value| words(value).any(|word| word == COUNTER || word == LEFT)) {
            return Ok(false);
        }
        let start = BTreeMap::from([(var.to_owned(), COUNTER.to_owned())]);
        let Some(once) = self.pass(b, scope, body, start.clone(), (depth, n))? else { return Ok(false) };
        // What counts up by itself from pass to pass, and what each pass sets anew.
        let (mut counts, mut set, mut seeds) = (BTreeMap::new(), Vec::new(), start);
        for (name, value) in &once.changes {
            let (now, was) = (value.as_deref(), b.vars.get(name).map(String::as_str));
            if name == var {
                if now != Some(COUNTER) {
                    return Ok(false);
                }
                continue;
            }
            if now == was {
                continue;
            }
            let (Some(now), false) = (now, name.contains(':')) else { return Ok(false) };
            if let Some(by) = was.and_then(|was| algebra::together(now, -1., was)) {
                let passed = expr::combine(COUNTER, "-", &first.to_string())?;
                let value = expr::combine(was.unwrap_or("0"), "+", &expr::combine(&passed, "*", &by.to_string())?)?;
                seeds.insert(name.clone(), b.shared.keep(value)?);
                counts.insert(name.clone(), by);
            } else {
                seeds.insert(name.clone(), LEFT.to_owned());
                set.push(name.clone());
            }
        }
        let drawn = if counts.is_empty() && set.is_empty() {
            once
        } else {
            let Some(again) = self.pass(b, scope, body, seeds.clone(), (depth, n))? else { return Ok(false) };
            if again.closed != once.closed {
                return Ok(false);
            }
            again
        };
        let left = marked(&b.shared, LEFT);
        let result = |name: &str| drawn.changes.get(name).and_then(Option::as_deref);
        let steady = counts.iter().all(|(name, by)| result(name).is_some_and(|now| algebra::together(now, -1., &seeds[name]) == Some(*by)))
            && drawn
                .changes
                .keys()
                .all(|name| name == var || seeds.contains_key(name) || result(name) == b.vars.get(name).map(String::as_str));
        if !steady {
            return Ok(false);
        }
        let keep = |formula: String| b.shared.keep(formula);
        let test = keep(expr::combine(last, ">=", &first.to_string())?)?;
        // How many passes there are, where there is one.
        let whole = keep(format!("rounddown({last})"))?;
        let passes = expr::combine(&whole, "-", &(first - 1).to_string())?;
        let pass = Pass { shared: &b.shared, marked: marked(&b.shared, COUNTER), first, steps: Default::default() };
        let mut made = Vec::new();
        for (key, mut item) in DRAWN.into_iter().zip(drawn.drawn).flat_map(|(key, items)| items.into_iter().map(move |item| (key, item))) {
            let mut texts = Vec::new();
            super::texts(&item, &mut texts);
            if item.get("void").is_some() || texts.iter().any(|text| mentions(&left, text)) {
                return Ok(false);
            }
            let by = if key == "forms" { pass.travel(&mut item).map(Vec::from) } else { pass.shift(&mut item).map(Vec::from) };
            let Some(by) = by else { return Ok(false) };
            item["visible"] = json!(flow::both(&b.shared, &item["visible"].as_str().map(str::to_owned), &Some(test.clone()))?);
            if by.iter().any(|by| by != "0") {
                let count = if clip { format!("max(1,min({MOST},{passes}))") } else { format!("max(1,{passes})") };
                let count = if !clip || by.iter().any(|by| number(by).is_ok_and(|x| x != 0.)) {
                    count
                } else {
                    // Passes that draw over each other are one.
                    let far: Vec<_> = by.iter().filter(|by| *by != "0").map(|by| format!("abs({by})")).collect();
                    format!("if({}<0.001,1,{count})", far.join("+"))
                };
                let row: Vec<String> = std::iter::once(keep(count)?).chain(by).collect();
                if let Some(rows) = item.get_mut("repeat") {
                    let Some(rows) = rows.as_array_mut() else { return Ok(false) };
                    if rows.len() >= if key == "forms" { 3 } else { 2 } {
                        return Ok(false);
                    }
                    rows.push(json!(row));
                } else {
                    item["repeat"] = json!([row]);
                }
            }
            made.push((key, item));
        }
        let mut after = vec![(var.to_owned(), format!("if({test},({whole})+(1),{first})"))];
        for (name, by) in &counts {
            let was = b.vars.get(name).cloned().unwrap_or_else(|| "0".into());
            let more = expr::combine(&was, "+", &expr::combine(&passes, "*", &by.to_string())?)?;
            after.push((name.clone(), format!("if({test},{more},{was})")));
        }
        for name in &set {
            let was = b.vars.get(name).cloned().unwrap_or_else(|| "0".into());
            let Some(now) = result(name).and_then(|now| pass.last_assignment(now, &whole, &was, &left, set.len() == 1)) else {
                return Ok(false);
            };
            after.push((name.clone(), if now == was { now } else { format!("if({test},{now},{was})") }));
        }
        let after = after.into_iter().map(|(name, value)| Ok((name, keep(value)?))).collect::<Result<Vec<_>>>()?;
        for (name, value) in after {
            b.vars.insert(name, value);
        }
        // Each says itself when it is there.
        let outer = b.guard.take();
        let result = made.into_iter().try_for_each(|(key, item)| b.step().and_then(|()| b.push(key, item)));
        b.guard = outer;
        if result.is_ok() && drawn.closed {
            scope.first_form = mapping::count(b);
        }
        result.map(|()| true)
    }
}

#[test]
fn opening_master_array_tallies_moves_and_preserves_projection_axes() {
    use openarchistudio_oas::formula::eval;
    let draw = |script: &str| -> Result<Builder> {
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut context = Context::new(&catalog, &loaded, &mut issues);
        let entry = Entry { path: "Screen.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script.into());
        let mut b = Builder::new();
        b.shared.on = true;
        b.size_trial = true;
        b.input("Width", "length", json!(610))?;
        b.input("Raised", "yesno", json!(0))?;
        b.vars.insert("a".into(), "(Width / 1000)".into());
        b.vars.insert("high".into(), "Raised".into());
        context.run(&mut b, &entry, &scripts, "3DSC", Frame::default())?;
        Ok(b)
    };
    let source = "n=int(a/0.14)
        pitch=a/n
        steps=0
        cap=0
        addx 0.02
        for j=1 to n
            block 0.08,0.03,0.05
            heading=90
            gosub 8
            addx pitch
            steps=steps+1
        next j
        if cap then
            block 0.03,0.03,0.05
        endif
        del steps + cap * 2
        steps=0
        for j=1 to n-1
            addx 0.08
            block pitch-0.08,0.02,0.05
            del 1
            addx pitch
            steps=steps+1
        next j
        del steps
        steps=0
        heading=90
        gosub 8
        block 0.1,0.1,0.1
        end
        8:
        base
        rotz heading
        vert 0,0,0
        vert 1,0,0
        vert 0,1,0
        vert 0,0,1
        coor 2,-1,-2,-3,-4
        body 1
        del 1
        return";
    let b = draw(source).unwrap();
    let evaluate = |b: &Builder, width: f64, raised: f64| {
        let mut values = BTreeMap::from([("Width".to_owned(), width), ("Raised".to_owned(), raised)]);
        for (name, formula) in b.shared.list.borrow().iter() {
            if let Ok(value) = eval(formula, &mut |k| values.get(k).copied().ok_or_else(String::new)) {
                values.insert(name.clone(), value);
            }
        }
        move |x: &Value| eval(x.as_str().unwrap(), &mut |k| values.get(k).copied().ok_or_else(String::new)).unwrap()
    };
    let forms = b.data["forms"].as_array().unwrap();
    assert_eq!(forms.len(), 3);
    assert_eq!(forms[0]["texture_map"]["projection"], "box");
    assert!(forms[0]["texture_map"].get("shared").is_none());
    assert_eq!(forms[1]["texture_map"]["shared"], true);
    assert_eq!(forms[2]["profile"][0][0], "20");
    assert!(!b.data["forms"].to_string().contains("Loop_"));
    for (width, count) in [(610., 4.), (880., 6.)] {
        let number = evaluate(&b, width, 0.);
        for (form, items, x) in [(&forms[0], count, 20.), (&forms[1], count - 1., 100.)] {
            let axis = &form["repeat"][0];
            assert_eq!(number(&axis[0]), items);
            assert!((number(&axis[1]) - width / count).abs() < 1e-6);
            assert!((number(&form["profile"][0][0]) - x).abs() < 1e-6);
        }
    }
    let split = source.replace("addx 0.02", "if high then\naddy 0.1\nendif\naddx 0.02");
    let alternative = draw(&split).unwrap();
    let repeated: Vec<_> = alternative.data["forms"].as_array().unwrap().iter().filter(|f| f.get("repeat").is_some()).collect();
    assert_eq!(repeated.len(), 4);
    assert!(repeated.iter().all(|f| f["visible"].is_string() && f["texture_map"]["projection"] == "box"));
    for high in [0., 1.] {
        let read = evaluate(&alternative, 610., high);
        let mut active = 0;
        for form in &repeated {
            if read(&form["visible"]) == 0. {
                continue;
            }
            active += 1;
            if let Some(test) = form["texture_map"].get("enabled") {
                assert_ne!(read(test), 0.);
            }
            assert!((read(&form["profile"][0][1]) - 100. * high).abs() < 1e-6);
        }
        assert_eq!(active, 2);
    }
    for (before, after) in [
        ("steps=steps+1", "steps=steps+2"),
        ("cap=0", "cap=high"),
        ("del steps +", "del n +"),
        ("addx pitch", "addx j"),
        ("rotz heading", "rotz heading+steps"),
        ("heading=90", "pitch=0.09"),
    ] {
        assert!(draw(&source.replace(before, after)).is_err(), "{after}");
    }
}

#[test]
fn advancing_array_shifts_after_a_pane_and_pops_the_count_plus_the_parent() {
    let draw = |script: &str| -> Result<Builder> {
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut context = Context::new(&catalog, &loaded, &mut issues);
        let entry = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script.into());
        let mut b = Builder::new();
        b.shared.on = true;
        b.input("Divisions", "integer", json!(2))?;
        b.vars.insert("divs".into(), "Divisions".into());
        context.run(&mut b, &entry, &scripts, "3DSC", Frame::default())?;
        Ok(b)
    };
    let row = "n = max(0, divs)
        pane = 0.1
        gap = 0.025
        addx 0.3
        addy 0.25
        for i = 1 to n + 1
            block 0.05, pane, 0.01
            addy pane + gap
        next i
        del n+2
        block 0.2, 0.2, 0.2";
    let b = draw(row).unwrap();
    let forms = b.data["forms"].as_array().unwrap();
    let original = draw("addx 0.3\naddy 0.25\nblock 0.05, 0.1, 0.01\ndel 1\nblock 0.2, 0.2, 0.2").unwrap();
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0]["profile"][0], original.data["forms"][0]["profile"][0]);
    assert_eq!(forms[0]["profile"][2][1], "350");
    assert_eq!(forms[1], original.data["forms"][1]);
    let copies = forms[0]["repeat"][0].as_array().unwrap();
    assert_eq!(&copies[1..], &[json!("0"), json!("125"), json!("0")]);
    let limit = expr::expr(&b, "n+1").unwrap();
    assert!(copies[0].as_str().unwrap().contains(&limit));
    assert!(b.vars["i"].contains(&format!("(rounddown({limit}))+(1)")));
    assert!(!b.data["forms"].to_string().contains("Loop_"));
    for (before, after) in [("del n+2", "del n"), ("del n+2", "del divs+2"), ("pane + gap", "pane + i")] {
        assert!(draw(&row.replace(before, after)).is_err(), "{after}");
    }
}

#[test]
fn loop_names_follow_new_transitive_dependencies_without_changing_an_earlier_pass() {
    let shared = Shared { on: true, ..Default::default() };
    let local = |s: &str| shared.named(s.to_owned(), 0).unwrap();
    let index = local("Loop_Counter + 1");
    let other = local("Loop_Counter2 + 1");
    let first = marked(&shared, COUNTER);
    assert!(first.contains(&index) && !first.contains(&other));
    assert!(!marked(&shared, LEFT).contains(&index));
    let previous = local("Loop_Left + 3");
    let sum = local(&format!("{index} + {previous}"));
    let twice = local(&format!("{sum} * 2"));
    let next = marked(&shared, COUNTER);
    let carried = marked(&shared, LEFT);
    assert!(!first.contains(&sum));
    assert!(next.contains(&twice) && !next.contains(&previous));
    assert!(carried.contains(&twice) && carried.contains(&previous));
    assert!(std::rc::Rc::ptr_eq(&next, &marked(&shared, COUNTER)));
    assert!(!marked(&Shared::default(), COUNTER).contains(&index));
}
