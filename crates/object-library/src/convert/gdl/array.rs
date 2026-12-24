//! A loop the inputs make as long as they like, each pass of which draws the same a step further on: a native array of what
//! one pass draws. The pass is read once with a name in place of its counter, so what it draws says how it moves.
use super::*;

/// Stands for the counter.
const COUNTER: &str = "Loop_Counter";
/// Stands for what the pass before this one left in a variable.
const LEFT: &str = "Loop_Left";
/// As many as `repeat` takes.
const MOST: &str = "256";

/// The names a formula that mentions `mark` goes by, and `mark` itself.
fn marked(shared: &Shared, mark: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::from([mark.to_owned()]);
    for (name, formula) in shared.list.borrow().iter() {
        if mentions(&found, formula) {
            found.insert(name.clone());
        }
    }
    found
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
    marked: BTreeSet<String>,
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
            let named = self.shared.list.borrow().iter().find(|(name, _)| name == formula).map(|(_, formula)| formula.clone())?;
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

    /// Make `mark` the one of the first pass, and tell how far the next stands from it along x and y.
    fn shift(&self, mark: &mut Value) -> Option<[String; 2]> {
        let mut by = None;
        for (key, node) in mark.as_object_mut()? {
            match key.as_str() {
                "line" | "arc" | "dot" | "fill" | "text" => self.points(node, &mut by)?,
                _ => self.still(node)?,
            }
        }
        Some(by.unwrap_or_else(|| ["0".into(), "0".into()]))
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
        let (mut points, mut limits, mut steps) = (None, [None, None], None::<&mut Vec<Value>>);
        for (key, node) in form.as_object_mut()? {
            match key.as_str() {
                "profile" | "sketch" | "holes" | "circle" | "top" | "axis" => self.points(node, &mut points)?,
                "from" if !turned => limits[0] = Some(self.settle(node)?),
                "to" if !turned => limits[1] = Some(self.settle(node)?),
                "transforms" => steps = node.as_array_mut(),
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

/// Where a script stands before it tries something.
struct Start {
    state: flow::State,
    layers: Vec<flow::Changes>,
    guard: Option<String>,
    size: usize,
    needs: Vec<String>,
    choice: Option<String>,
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
    /// Forms first.
    drawn: [Vec<Value>; 2],
}

/// What a pass draws, by its lists.
const DRAWN: [&str; 2] = ["forms", "symbols"];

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
        b.vars.branches.push(flow::Changes::new());
        for (name, value) in seeds {
            b.vars.insert(name, value);
        }
        let line = *n;
        let exit = self.block(b, scope, body, depth, n);
        *n = line;
        let ended = exit.as_ref().is_ok_and(flow::Exit::runs) && scope.kept() == kept && b.vars.branches.len() == start.layers.len() + 1;
        let changes = if ended { b.vars.finish_branch()? } else { flow::Changes::new() };
        // Back at its variables, a pass that ends stands where it began.
        let same = ended && scope.state(b) == start.state;
        if scope.kept() != kept {
            return Err("loop state change".into());
        }
        let drawn = start.back(b, scope);
        Ok(same.then_some(Left { changes, drawn }))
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
        let done = self.array(b, scope, body, (var, high, last), (depth, n))?;
        if !done {
            start.back(b, scope);
        } else if low < high {
            let after = b.shared.keep(format!("max((rounddown({last}))+(1),{first})"))?;
            b.vars.insert(var.to_owned(), after);
        }
        Ok(done)
    }

    /// Draw a loop from `first` up to what the inputs make of `last`, or say that it is no array.
    fn array(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'_>,
        body: &flow::Lines,
        (var, first, last): (&str, i64, &str),
        (depth, n): (u8, &mut usize),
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
            again
        };
        let left = marked(&b.shared, LEFT);
        let result = |name: &str| drawn.changes.get(name).and_then(Option::as_deref);
        let steady = counts.iter().all(|(name, by)| result(name).is_some_and(|now| algebra::together(now, -1., &seeds[name]) == Some(*by)))
            && set.iter().all(|name| result(name).is_some_and(|now| !mentions(&left, now)))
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
                let count = format!("max(1,min({MOST},{passes}))");
                let count = if by.iter().any(|by| number(by).is_ok_and(|x| x != 0.)) {
                    count
                } else {
                    // Passes that draw over each other are one.
                    let far: Vec<_> = by.iter().filter(|by| *by != "0").map(|by| format!("abs({by})")).collect();
                    format!("if({}<0.001,1,{count})", far.join("+"))
                };
                let row: Vec<String> = std::iter::once(keep(count)?).chain(by).collect();
                item["repeat"] = json!([row]);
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
            let Some(now) = result(name).and_then(|now| pass.at(now, &whole)) else { return Ok(false) };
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
        result.map(|()| true)
    }
}
