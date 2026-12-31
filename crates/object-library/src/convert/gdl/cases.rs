//! What a formula comes to where a test holds. Inside a branch the inputs that chose it say more than the formula alone: the arm
//! for two rows knows how many axes a loop over the rows has left.
use super::*;

/// The most ways the inputs may fall out that one question tries.
const WAYS: usize = 128;
/// The most parts the formulas of one question have.
const PARTS: usize = 1024;

/// A part of a formula, made of those before it.
enum Node {
    Number(f64),
    /// Up to the inputs.
    Open,
    /// How an input stands to a level.
    Input(usize, fn(f64, f64) -> f64, f64),
    Two(fn(f64, f64) -> f64, usize, usize),
    If([usize; 3]),
}

type Span = (f64, f64);

/// Anything at all.
const ANY: Span = (f64::NEG_INFINITY, f64::INFINITY);

/// What a sum, a product or the like of two others can be.
fn span(op: &str, a: Span, b: Span) -> Span {
    // Nothing times whatever there is.
    let times = |x: f64, y: f64| if x == 0. || y == 0. { 0. } else { x * y };
    let product = |b: Span| {
        let all = [times(a.0, b.0), times(a.0, b.1), times(a.1, b.0), times(a.1, b.1)];
        (all.into_iter().fold(f64::INFINITY, f64::min), all.into_iter().fold(f64::NEG_INFINITY, f64::max))
    };
    let span = match op {
        "+" => (a.0 + b.0, a.1 + b.1),
        "-" => (a.0 - b.1, a.1 - b.0),
        "*" => product(b),
        "/" if b.0 > 0. || b.1 < 0. => product((1. / b.1, 1. / b.0)),
        "min" => (a.0.min(b.0), a.1.min(b.1)),
        "max" => (a.0.max(b.0), a.1.max(b.1)),
        _ => ANY,
    };
    if span.0.is_nan() || span.1.is_nan() { ANY } else { span }
}

/// What the square of one can be.
fn squared((a, b): Span) -> Span {
    let most = (a * a).max(b * b);
    if a <= 0. && b >= 0. { (0., most) } else { ((a * a).min(b * b), most) }
}

/// How two that stay well apart stand to each other.
fn apart(op: &str, a: Span, b: Span) -> Option<f64> {
    let gap = 1e-9 * [a.0, a.1, b.0, b.1].into_iter().filter(|x| x.is_finite()).fold(1., |most: f64, x| most.max(x.abs()));
    let sign = if a.1 < b.0 - gap {
        -1.
    } else if a.0 > b.1 + gap {
        1.
    } else {
        return None;
    };
    compared(op, false).map(|f| f(sign, 0.))
}

/// A formula out of the brackets around all of it.
fn bare(mut text: &str) -> &str {
    while let Some(inner) = algebra::inner(text) {
        text = inner;
    }
    text
}

type Local = (String, String);
type Question = (String, String);

/// The complete list of named formulas the proof actually inspected,
/// including operands seen only through a bound or a surrounding guard.
#[derive(Default)]
struct Terms<'a> {
    list: &'a [Local],
    read: Vec<&'a Local>,
    incomplete: bool,
    missing: bool,
}

impl<'a> Terms<'a> {
    fn lookup(&mut self, name: &str) -> Option<&'a str> {
        if !name.starts_with("Value_") {
            return None;
        }
        let Some(pair) = Shared::local(self.list, name) else {
            // A missing local can turn up in a later pass.
            self.incomplete = true;
            self.missing = true;
            return None;
        };
        if !self.incomplete {
            if self.read.len() < PARTS && !pair.1.trim().is_empty() {
                self.read.push(pair);
            } else {
                self.incomplete = true;
            }
        }
        Some(&pair.1)
    }
}

struct Proof {
    result: Option<f64>,
    terms: Vec<std::rc::Rc<Local>>,
}

/// Only for repeated passes over one part. A local number is meaningful
/// solely with its exact definition in this pass.
#[derive(Default)]
pub(in crate::convert) struct Questions {
    asked: BTreeMap<Question, Proof>,
    texts: BTreeSet<std::rc::Rc<Local>>,
    bytes: usize,
}

impl Questions {
    fn get(&self, key: &Question, list: &[Local]) -> Option<Option<f64>> {
        let saved = self.asked.get(key)?;
        saved.terms.iter().all(|term| Shared::lookup(list, &term.0) == Some(term.1.as_str())).then_some(saved.result)
    }

    fn keep(&mut self, key: &Question, result: Option<f64>, mut source: Terms<'_>) {
        const LIMIT: usize = 2 << 20;
        if source.incomplete
            || key.0.trim().is_empty()
            || key.1.trim().is_empty()
            || self.asked.len() >= 8192
            || self.bytes >= LIMIT
            || self.asked.contains_key(key)
        {
            return;
        }
        source.read.sort_unstable_by_key(|pair| &pair.0);
        source.read.dedup();
        let size = size_of::<(Question, Proof)>() + key.0.len() + key.1.len() + source.read.len() * size_of::<std::rc::Rc<Local>>();
        if size > LIMIT - self.bytes {
            return;
        }
        let mut terms = Vec::with_capacity(source.read.len());
        for pair in source.read {
            if let Some(text) = self.texts.get(pair) {
                terms.push(text.clone());
            } else {
                let extra = size_of::<Local>() + pair.0.len() + pair.1.len();
                if extra + size > LIMIT - self.bytes {
                    return;
                }
                self.bytes += extra;
                let text = std::rc::Rc::new(pair.clone());
                self.texts.insert(text.clone());
                terms.push(text);
            }
        }
        self.bytes += size;
        self.asked.insert(key.clone(), Proof { result, terms });
    }
}

struct Cases<'a, 'b> {
    shared: &'a Shared,
    terms: &'a mut Terms<'b>,
    nodes: Vec<Node>,
    /// Whether each comes to a number however the inputs stand, and which of them it asks.
    tells: Vec<(bool, u64)>,
    /// The least and the most each can be, whatever the inputs.
    spans: Vec<Span>,
    // The question and its local definitions outlive this one graph.
    // Share their text, including clauses reached through an alias.
    named: BTreeMap<&'a str, usize>,
    /// What stands to its levels in the tests.
    inputs: Vec<(String, Vec<f64>)>,
}

fn compared(op: &str, over: bool) -> Option<fn(f64, f64) -> f64> {
    let op = match (op, over) {
        ("<", true) => ">",
        (">", true) => "<",
        ("<=", true) => ">=",
        (">=", true) => "<=",
        _ => op,
    };
    Some(match op {
        "<" => |x, y| f64::from(x < y),
        ">" => |x, y| f64::from(x > y),
        "<=" => |x, y| f64::from(x <= y),
        ">=" => |x, y| f64::from(x >= y),
        "=" => |x, y| f64::from(x == y),
        "<>" => |x, y| f64::from(x != y),
        _ => return None,
    })
}

impl<'a> Cases<'a, '_> {
    fn push(&mut self, node: Node) -> Option<usize> {
        let tells = match &node {
            Node::Number(_) => (true, 0),
            Node::Open => (false, 0),
            Node::Input(i, ..) => (true, 1 << i),
            Node::Two(_, a, b) => (self.tells[*a].0 && self.tells[*b].0, self.tells[*a].1 | self.tells[*b].1),
            Node::If(of) => (of.iter().all(|i| self.tells[*i].0), of.iter().fold(0, |all, i| all | self.tells[*i].1)),
        };
        let span = match &node {
            Node::Number(x) => (*x, *x),
            Node::Input(..) => (0., 1.),
            _ => ANY,
        };
        self.nodes.push(node);
        self.tells.push(tells);
        self.spans.push(span);
        (self.nodes.len() <= PARTS).then_some(self.nodes.len() - 1)
    }

    /// `a op b` worked out.
    fn both(&mut self, op: &str, f: fn(f64, f64) -> f64, a: usize, b: usize) -> Option<usize> {
        let span = span(op, self.spans[a], self.spans[b]);
        let i = self.push(Node::Two(f, a, b))?;
        self.spans[i] = span;
        Some(i)
    }

    /// Logical terms used as offsets still have a range when the choice
    /// itself is undecided. Keep the node and its inputs for evaluation.
    fn boolean(&mut self, node: Node) -> Option<usize> {
        let i = self.push(node)?;
        self.spans[i] = (0., 1.);
        Some(i)
    }

    /// What `arm` can be where `test` holds, or where it does not. A choice that keeps something in bounds asks of the thing itself.
    fn bound(&mut self, test: &'a str, arm: &str, holds: bool, depth: usize) -> Option<Span> {
        let formula = self.terms.lookup(bare(test));
        let (a, op, b) = algebra::sides(bare(formula.unwrap_or(test)))?;
        let (own, other) = [(a, b), (b, a)].into_iter().find(|(own, _)| bare(own) == bare(arm) && numeric(own).is_none())?;
        let other = self.node(other, depth + 1)?;
        let (least, most) = self.spans[other];
        let below = matches!(op, "<" | "<=") == holds;
        matches!(op, "<" | "<=" | ">" | ">=").then_some(())?;
        Some(if below == (bare(own) == bare(a)) { (f64::NEG_INFINITY, most) } else { (least, f64::INFINITY) })
    }

    /// `a op b`, where the inputs have a say in it.
    fn compare(&mut self, a: &str, op: &str, b: &str) -> Option<usize> {
        let (part, level, over) = match self.shared.comparisons.borrow_mut().get(a, b)? {
            algebra::Difference::Fixed(value) => return self.push(Node::Number(compared(op, false)?(value, 0.))),
            algebra::Difference::Level(part, level, over) => (part, level, over),
        };
        let i = self.inputs.iter().position(|(known, _)| *known == part).unwrap_or_else(|| {
            self.inputs.push((part, Vec::new()));
            self.inputs.len() - 1
        });
        let levels = &mut self.inputs[i].1;
        if !levels.contains(&level) {
            levels.push(level);
        }
        (i < 64).then_some(())?;
        self.push(Node::Input(i, compared(op, over)?, level))
    }

    /// A formula that is asked whether it holds.
    fn test(&mut self, text: &'a str, depth: usize) -> Option<usize> {
        let node = self.node(text, depth)?;
        match apart("<>", self.spans[node], (0., 0.)) {
            _ if self.tells[node].0 => Some(node),
            Some(x) => self.push(Node::Number(x)),
            None => self.compare(text, "<>", "0"),
        }
    }

    fn node(&mut self, text: &'a str, depth: usize) -> Option<usize> {
        if let Some(x) = numeric(text) {
            return self.push(Node::Number(x));
        }
        if depth > 128 {
            return None;
        }
        if let Some(inner) = algebra::inner(text) {
            return self.node(inner, depth + 1);
        }
        // A guarded interval can stand for a whole expression, including
        // a difference of two lengths. Match it before splitting the sum.
        if let Some(node) = self.named.get(text) {
            return Some(*node);
        }
        if let Some((a, op, b)) = algebra::sides(text) {
            let (x, y) = (self.node(a, depth + 1)?, self.node(b, depth + 1)?);
            let told = self.tells[x].0 && self.tells[y].0;
            return match op {
                "+" => self.both(op, |x, y| x + y, x, y),
                "-" => self.both(op, |x, y| x - y, x, y),
                "*" => self.both(op, |x, y| x * y, x, y),
                "/" => self.both(op, |x, y| x / y, x, y),
                op if apart(op, self.spans[x], self.spans[y]).is_some() => {
                    self.push(Node::Number(apart(op, self.spans[x], self.spans[y])?))
                }
                // A proof used to drop a buffer path has to agree both
                // with exact script comparisons and with the native
                // expression evaluator's relative tolerance. A non-finite
                // result makes evaluation leave the question open.
                "=" | "<>" if told && self.shared.limits.is_some() => {
                    fn same(x: f64, y: f64) -> f64 {
                        if x != y && (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.) { f64::NAN } else { f64::from(x == y) }
                    }
                    let f: fn(f64, f64) -> f64 = if op == "=" { same } else { |x, y| 1. - same(x, y) };
                    self.push(Node::Two(f, x, y))
                }
                op if told => self.boolean(Node::Two(compared(op, false)?, x, y)),
                op => self.compare(a, op, b),
            };
        }
        if let Some((a, times)) = algebra::power(text) {
            let (a, Some(times)) = (self.node(a, depth + 1)?, numeric(times)) else { return self.push(Node::Open) };
            if let Node::Number(x) = self.nodes[a] {
                return self.push(Node::Number(x.powf(times)));
            }
            let i = self.push(Node::Open)?;
            if times == 2. {
                self.spans[i] = squared(self.spans[a]);
            }
            return Some(i);
        }
        if let Some((call, parts)) = text.strip_suffix(')').and_then(|text| text.split_once('('))
            && let Ok(parts) = arguments(parts)
        {
            return match (call, parts.as_slice()) {
                ("not", [a]) => {
                    let a = self.test(a, depth + 1)?;
                    self.boolean(Node::Two(|x, _| f64::from(x == 0.), a, a))
                }
                ("and" | "or", [first, rest @ ..]) => {
                    let mut all = self.test(first, depth + 1)?;
                    for part in rest {
                        let part = self.test(part, depth + 1)?;
                        let both = Node::Two(|x, y| f64::from(x != 0. && y != 0.), all, part);
                        let one = Node::Two(|x, y| f64::from(x != 0. || y != 0.), all, part);
                        all = self.boolean(if call == "and" { both } else { one })?;
                    }
                    Some(all)
                }
                ("if", [test, a, b]) => {
                    let asked = self.test(test, depth + 1)?;
                    if let Node::Number(x) = self.nodes[asked] {
                        return self.node(if x != 0. { a } else { b }, depth + 1);
                    }
                    let of = [asked, self.node(a, depth + 1)?, self.node(b, depth + 1)?];
                    let [a, b] = [(a, of[1], true), (b, of[2], false)].map(|(arm, node, holds)| {
                        let (own, bound) = (self.spans[node], self.bound(test, arm, holds, depth).unwrap_or(ANY));
                        (own.0.max(bound.0), own.1.min(bound.1))
                    });
                    let i = self.push(Node::If(of))?;
                    self.spans[i] = (a.0.min(b.0), a.1.max(b.1));
                    Some(i)
                }
                ("min" | "max", [a, b]) => {
                    let (a, b) = (self.node(a, depth + 1)?, self.node(b, depth + 1)?);
                    self.both(call, if call == "min" { f64::min } else { f64::max }, a, b)
                }
                ("abs" | "sqrt", [a]) => {
                    let a = self.node(a, depth + 1)?;
                    let f = if call == "abs" { f64::abs } else { f64::sqrt };
                    if let Node::Number(x) = self.nodes[a] {
                        return self.push(Node::Number(f(x)));
                    }
                    let (least, most) = if call == "abs" { squared(self.spans[a]) } else { self.spans[a] };
                    let i = self.push(Node::Open)?;
                    self.spans[i] = (least.max(0.).sqrt(), most.max(0.).sqrt());
                    Some(i)
                }
                _ => self.push(Node::Open),
            };
        }
        let node = match self.terms.lookup(text) {
            Some(formula) => self.node(formula, depth + 1)?,
            None => {
                let i = self.push(Node::Open)?;
                if let Some(span) = self.shared.limits.as_ref().and_then(|limits| limits.bounds.get(text)) {
                    self.spans[i] = *span;
                }
                i
            }
        };
        self.named.insert(text, node);
        Some(node)
    }

    /// What `test` is all of.
    fn all_of(&mut self, test: &'a str, depth: usize, found: &mut Vec<&'a str>, left: &mut usize) -> Option<()> {
        // A named conjunction can share both children with a previous one.
        // Bound its expansion even when the clauses share their storage.
        *left = left.checked_sub(1)?;
        if let Some(parts) = test.strip_prefix("and(").and_then(|test| test.strip_suffix(')'))
            && let Ok(parts) = arguments(parts)
        {
            return parts.iter().try_for_each(|part| self.all_of(part, depth, found, left));
        }
        match self.terms.lookup(test) {
            Some(formula) if depth < 128 && formula.starts_with("and(") => self.all_of(formula, depth + 1, found, left),
            _ => {
                found.push(test);
                Some(())
            }
        }
    }

    /// Check the product before allocating positions. For n distinct levels
    /// there are n levels, n-1 gaps and two outside regions.
    fn fits(&self, mut inputs: u64) -> bool {
        let mut remaining = WAYS;
        while inputs != 0 {
            let i = inputs.trailing_zeros() as usize;
            inputs &= inputs - 1;
            remaining /= 2 * self.inputs[i].1.len() + 1;
            if remaining == 0 {
                return false;
            }
        }
        true
    }

    /// Where the inputs of `asked` may stand: on each level, between two, and past the last.
    fn ways(&self, asked: u64) -> Option<Vec<(usize, Vec<f64>)>> {
        let mut count = 1usize;
        let mut ways = Vec::new();
        for (i, (_, levels)) in self.inputs.iter().take(u64::BITS as usize).enumerate().filter(|(i, _)| asked & (1 << i) != 0) {
            let mut levels = levels.clone();
            levels.sort_by(f64::total_cmp);
            let (first, last) = (levels.first()?, levels.last()?);
            let mut at = vec![first - 1., last + 1.];
            at.extend(levels.windows(2).map(|pair| (pair[0] + pair[1]) / 2.));
            at.extend(&levels);
            count = count.checked_mul(at.len()).filter(|count| *count <= WAYS)?;
            ways.push((i, at));
        }
        Some(ways)
    }

    /// Extra clauses can contribute many nodes and then turn out to
    /// be independent. Keep only the ancestors of the questions we ask.
    fn needed(&self, asked: usize, known: &[usize]) -> Vec<usize> {
        let mut relevant = vec![false; self.nodes.len()];
        relevant[asked] = true;
        for &i in known {
            relevant[i] = true;
        }
        let mut order = Vec::new();
        for (i, node) in self.nodes.iter().enumerate().rev() {
            if !relevant[i] {
                continue;
            }
            order.push(i);
            match node {
                Node::If(indices) => {
                    for &index in indices {
                        relevant[index] = true;
                    }
                }
                Node::Two(_, a, c) => {
                    relevant[*a] = true;
                    relevant[*c] = true;
                }
                _ => {}
            }
        }
        order.reverse();
        order
    }

    /// The same slots can be reused at each position. Every operand is
    /// recalculated before a node which depends on it.
    fn evaluate(&self, order: &[usize], at: &[f64], values: &mut [Option<f64>]) {
        for &i in order {
            let value = match &self.nodes[i] {
                Node::Number(x) => Some(*x),
                Node::Open => None,
                Node::Input(i, f, level) => Some(f(at[*i], *level)),
                Node::Two(f, a, b) => values[*a].zip(values[*b]).map(|(a, b)| f(a, b)),
                Node::If([test, a, b]) => values[*test].and_then(|x| if x != 0. { values[*a] } else { values[*b] }),
            };
            values[i] = value.filter(|x| x.is_finite());
        }
    }

    fn constant(&self, asked: usize) -> Option<f64> {
        match self.nodes[asked] {
            Node::Number(x) => x.is_finite().then_some(x),
            Node::Open => None,
            _ => {
                let mut values = vec![None; self.nodes.len()];
                self.evaluate(&self.needed(asked, &[]), &vec![0.; self.inputs.len()], &mut values);
                values[asked]
            }
        }
    }
}

/// A guard can be checked for reachability, simplified for a dialog,
/// then used to resolve many different stack depths. All three ask the
/// same question at each value. Invalidate the answers on local rollback.
#[derive(Default)]
pub(in crate::convert) struct ChoiceAnswers {
    formulas: BTreeMap<String, Vec<Answer>>,
    bytes: usize,
    /// One bit per selector in the current input domain, one word per
    /// local (bounded by MAX_NAMES). Reset with the answers on rollback.
    selectors: Vec<u64>,
}

struct Answer {
    name: String,
    bits: u64,
    result: Option<f64>,
}

fn at_choice(shared: &Shared, list: &[Local], formula: &str, name: &str, value: f64) -> Option<f64> {
    const LIMIT: usize = 512 << 10;
    let bits = value.to_bits();
    let mut saved = shared.choice_answers.borrow_mut();
    if let Some(answers) = saved.formulas.get(formula)
        && let Some(answer) = answers.iter().find(|a| a.bits == bits && a.name == name)
    {
        return answer.result;
    }
    let mut terms = Terms { list, incomplete: true, ..Default::default() };
    let result = evaluate_choice(shared, &mut terms, formula, name, value);
    // Charge for a separate key even where several values share its text.
    // Exhaustion merely makes subsequent questions rebuild their graph.
    let size = size_of::<(String, Vec<Answer>, Answer)>() + formula.len() + name.len();
    if !terms.missing && size <= LIMIT - saved.bytes {
        saved.bytes += size;
        saved.formulas.entry(formula.to_owned()).or_default().push(Answer { name: name.into(), bits, result });
    }
    result
}

fn evaluate_choice(shared: &Shared, terms: &mut Terms<'_>, formula: &str, name: &str, value: f64) -> Option<f64> {
    let mut cases = Cases { shared, terms, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    let bound = cases.push(Node::Number(value))?;
    cases.named.insert(name, bound);
    let asked = cases.node(formula, 0)?;
    if cases.tells[asked] != (true, 0) {
        return None;
    }
    cases.constant(asked)
}

/// Many guards ask which of the same few selectors an expression reads.
/// A local can reuse its predecessors' dependencies, independent of the
/// guard and of the values at which the expression will be evaluated.
fn selector_bits(shared: &Shared, limits: &InputLimits, formulas: &[&str]) -> Option<u64> {
    if limits.choices.len() > u64::BITS as usize {
        return None;
    }
    let list = shared.list.borrow();
    let mut saved = shared.choice_answers.borrow_mut();
    let dependencies = |text: &str, previous: &[u64]| {
        let mut bits = 0;
        for word in words(text) {
            if let Some(number) = word.strip_prefix("Value_") {
                let i = number.parse::<usize>().ok()?.checked_sub(1)?;
                // Forward references may resolve later. Leave them to the
                // ordinary graph walk, including any noncanonical spelling.
                if list.get(i)?.0 != word {
                    return None;
                }
                bits |= previous.get(i)?;
            }
            if let Some(i) = limits.choices.keys().position(|key| key == word) {
                bits |= 1u64 << i;
            }
        }
        Some(bits)
    };
    for (_, text) in list.get(saved.selectors.len()..)? {
        let bits = dependencies(text, &saved.selectors)?;
        saved.selectors.push(bits);
    }
    formulas.iter().try_fold(0, |bits, text| Some(bits | dependencies(text, &saved.selectors)?))
}

fn choices_read<'a>(shared: &Shared, limits: &'a InputLimits, formulas: &[&str]) -> impl Iterator<Item = (&'a String, &'a Vec<f64>)> {
    let selected = selector_bits(shared, limits, formulas).ok_or_else(|| shared.reads(formulas.to_vec()));
    limits.choices.iter().enumerate().filter_map(move |(i, item)| {
        let used = match &selected {
            Ok(bits) => bits & (1u64 << i) != 0,
            Err(names) => names.contains(item.0),
        };
        used.then_some(item)
    })
}

fn selector<'a>(shared: &'a Shared, references: &[&str]) -> Option<(&'a str, &'a [f64])> {
    let limits = shared.limits.as_ref().filter(|s| s.profile && !s.choices.is_empty())?;
    let mut keys = choices_read(shared, limits, references);
    let (name, choices) = keys.next()?;
    if keys.next().is_some() || choices.is_empty() || choices.len() > WAYS {
        return None;
    }
    Some((name, choices))
}

/// A conditional projection on a profile can only be checked early if
/// every admitted value of a single selector decides its guard.
pub(super) fn profile_choice(shared: &Shared, guard: &str) -> bool {
    let Some((name, choices)) = selector(shared, &[guard]) else {
        return false;
    };
    let list = shared.list.borrow();
    choices.iter().all(|&x| at_choice(shared, &list, guard, name, x).is_some())
}

pub(super) fn mentions_profile(shared: &Shared, formula: &str) -> bool {
    shared.limits.as_ref().is_some_and(|s| s.profile && !s.choices.is_empty() && choices_read(shared, s, &[formula]).next().is_some())
}

/// In a dialog search a long list of exclusions may stand for a
/// single admitted value. Shorten it only when every admitted choice
/// yields exactly that truth table. The final VALUES is checked again.
pub(super) fn simple_choice(shared: &Shared, test: &str) -> Option<String> {
    let (name, choices) = selector(shared, &[test])?;
    let list = shared.list.borrow();
    let mut halves = [Vec::new(), Vec::new()];
    for &choice in choices {
        if choice.fract() != 0. || choice.abs() > 1e6 {
            return None;
        }
        let answer = at_choice(shared, &list, test, name, choice)?;
        halves[usize::from(answer != 0.)].push(choice);
    }
    let [no, yes] = halves;
    let shorter = match (&yes[..], &no[..]) {
        ([], _) => "0".into(),
        (_, []) => "1".into(),
        ([x], _) => format!("({name})=({x})"),
        (_, [x]) => format!("not(({name})=({x}))"),
        _ => return None,
    };
    (shorter.len() < test.len()).then_some(shorter)
}

/// A guard can leave just one possible stack depth for a finite
/// selector. Anything unknown must keep the original drawing stopped.
fn selected(shared: &Shared, guard: &str, formula: &str) -> Option<f64> {
    let (name, choices) = selector(shared, &[guard, formula])?;
    let list = shared.list.borrow();
    let mut result = None;
    for &value in choices {
        if at_choice(shared, &list, guard, name, value)? == 0. {
            continue;
        }
        let x = at_choice(shared, &list, formula, name, value)?;
        if result.replace(x).is_some_and(|prev| prev != x) {
            return None;
        }
    }
    result
}

/// A conditional PUT may leave an unusable count only for levels absent
/// from an integer selector. Bind one selector at a time. Any unknown, open
/// comparison or incomplete evaluation leaves that buffer path in play.
pub(super) fn excluded_by_choices(shared: &Shared, guard: &Option<String>, test: &str) -> bool {
    let Some(limits) = &shared.limits else { return false };
    if limits.choices.is_empty() {
        return false;
    }
    let both = guard.as_ref().map_or_else(|| test.to_owned(), |g| format!("and({g},{test})"));
    let list = shared.list.borrow();
    let mut left = WAYS;
    for (name, choices) in choices_read(shared, limits, &[&both]) {
        if choices.is_empty() || choices.len() > left {
            return false;
        }
        left -= choices.len();
        if choices.iter().all(|&x| at_choice(shared, &list, &both, name, x) == Some(0.)) {
            return true;
        }
    }
    false
}

/// Ordering a grid needs the sign of a separation, not its magnitude.
/// Only accept disjoint ranges beyond the comparison tolerance. Overlap
/// (even a single common endpoint) cannot prove order or coincidence.
pub(super) fn interval_order(shared: &Shared, a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let list = shared.list.borrow();
    let mut terms = Terms { list: &list, incomplete: true, ..Default::default() };
    let mut cases =
        Cases { shared, terms: &mut terms, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    let (x, y) = (cases.node(a, 0)?, cases.node(b, 0)?);
    let (left, right) = (cases.spans[x], cases.spans[y]);
    if left.0 > left.1 || right.0 > right.1 {
        return None;
    }
    Some(if apart("<", left, right)? == 1. { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater })
}

/// Two ends of a contour may separate only while a recess is deep
/// enough to draw it. A conjunct bounds exactly its operand, never a
/// similar expression or one arm of a disjunction. This proof only uses
/// intervals and does not participate in branch selection or its cache.
pub(super) fn separate(shared: &Shared, guard: &Option<String>, a: &str, b: &str) -> bool {
    let Some(test) = guard else { return false };
    let list = shared.list.borrow();
    let mut terms = Terms { list: &list, incomplete: true, ..Default::default() };
    let mut cases =
        Cases { shared, terms: &mut terms, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    let mut parts = Vec::new();
    let mut left = PARTS;
    if cases.all_of(test, 0, &mut parts, &mut left).is_none() {
        return false;
    }
    for &clause in &parts {
        let condition = cases.terms.lookup(bare(clause)).unwrap_or(clause);
        let Some((left, op, right)) = algebra::sides(bare(condition)) else { continue };
        if !matches!(op, "<" | "<=" | ">" | ">=") {
            continue;
        }
        let (key, level, lower) = match (numeric(left), numeric(right)) {
            (None, Some(x)) => (bare(left), x, op.starts_with('>')),
            (Some(x), None) => (bare(right), x, op.starts_with('<')),
            _ => continue,
        };
        if !level.is_finite() {
            continue;
        }
        let i = if let Some(&known) = cases.named.get(key) {
            known
        } else {
            let Some(i) = cases.push(Node::Open) else { return false };
            cases.named.insert(key, i);
            i
        };
        let span = &mut cases.spans[i];
        if lower {
            span.0 = span.0.max(level);
        } else {
            span.1 = span.1.min(level);
        }
        if span.0 > span.1 {
            return false;
        }
    }
    if cases.named.is_empty() {
        return false;
    }
    let (Some(x), Some(y)) = (cases.node(a, 0), cases.node(b, 0)) else { return false };
    apart("<>", cases.spans[x], cases.spans[y]) == Some(1.)
}

#[test]
fn dynamic_cut_method_logical_offsets_bound_both_arms_without_choosing_one() {
    let shared = Shared::default();
    for flag in ["and(left,right)", "or(left,right)", "not(left)", "((left)>(1))=((right)>(1))"] {
        let limit = format!("(0.25)+((0.08)*({flag}))");
        let run = format!("if((span)<({limit}),{limit},span)");
        let reach = format!("({run})*(max(1,rise))");
        assert_eq!(interval_order(&shared, &reach, "0.2"), Some(std::cmp::Ordering::Greater));
        assert_eq!(interval_order(&shared, &reach, "0.3"), None);
        assert_eq!(interval_order(&shared, &limit, "0.4"), Some(std::cmp::Ordering::Less));
        assert_eq!(settled(&shared, &None, flag), None);
    }
}

#[test]
fn branch_search_clip_uses_only_an_unconditional_bound_of_the_same_clearance() {
    let shared = Shared::default();
    let ends = |test: &str| separate(&shared, &Some(test.into()), "(-0.2)-(((x)-(y))*(0.6))", "(0.2)+(((x)-(y))*(0.6))");
    assert!(ends("and((flag)=(1),((x)-(y))>(0.01))"));
    assert!(ends("(0.01)<=((x)-(y))"));
    assert!(!ends("((x)-(y))<=(0.01)"));
    assert!(!ends("((x)-(z))>(0.01)"));
    assert!(!ends("or((flag)=(1),((x)-(y))>(0.01))"));
    assert!(!ends("and(((x)-(y))>(1),((x)-(y))<(0))"));
}

fn ask(shared: &Shared, terms: &mut Terms<'_>, test: &str, formula: &str) -> Option<f64> {
    let mut cases = Cases { shared, terms, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    let asked = cases.node(formula, 0)?;
    let mut inputs = cases.tells[asked].1;
    if inputs == 0 {
        // No surrounding test can constrain the result. Unresolved open
        // terms still return None, even under a non-empty guard.
        return cases.constant(asked);
    }
    // Additional conditions can only add levels, never remove them.
    if !cases.fits(inputs) {
        return None;
    }
    let mut parts = Vec::new();
    let mut left = PARTS;
    cases.all_of(test, 0, &mut parts, &mut left)?;
    let mut parts: Vec<usize> = parts.into_iter().filter_map(|part| cases.test(part, 0)).collect();
    // What has nothing to do with the formula says nothing of it, and what would take too many ways is left out.
    let mut known = Vec::new();
    while let Some(i) = parts.iter().position(|part| cases.tells[*part].1 & inputs != 0 && cases.fits(inputs | cases.tells[*part].1)) {
        let part = parts.swap_remove(i);
        inputs |= cases.tells[part].1;
        known.push(part);
    }
    let ways = cases.ways(inputs)?;
    let order = cases.needed(asked, &known);
    let mut values = vec![None; cases.nodes.len()];
    let mut at = vec![0.; cases.inputs.len()];
    let mut found = None;
    for mut way in 0..ways.iter().map(|(_, at)| at.len()).product() {
        for (i, places) in &ways {
            at[*i] = places[way % places.len()];
            way /= places.len();
        }
        cases.evaluate(&order, &at, &mut values);
        if known.iter().any(|part| values[*part] == Some(0.)) {
            continue;
        }
        let value = values[asked]?;
        if found.replace(value).is_some_and(|before| before != value) {
            return None;
        }
    }
    found
}

#[test]
fn branch_search_keeps_only_reachable_terms_and_limits_repeated_guards() {
    let shared = Shared { on: true, ..Shared::default() };
    let guard = Some("and((A)>(0),(B)=(1),(C)<(2))".into());
    assert_eq!(settled(&shared, &guard, "if((A)>(0),6,9)"), Some(6.));
    assert_eq!(settled(&shared, &guard, "if((C)<(2),8,3)"), Some(8.));
    assert_eq!(settled(&shared, &guard, "if((A)>(1),8,3)"), None);
    assert_eq!(settled(&shared, &guard, "((A)+(1))>(A)"), Some(1.));
    assert_eq!(settled(&shared, &guard, "if((A)>(0),(1)/(0),3)"), None);
    let mut repeated = "(A)>(0)".to_owned();
    for _ in 0..24 {
        repeated = shared.named(format!("and({repeated},{repeated})"), 0).unwrap();
    }
    assert_eq!(settled(&shared, &Some(repeated), "(A)>(0)"), None);
}

#[test]
fn branch_search_counts_levels_gaps_and_outside_regions_before_evaluation() {
    let shared = Shared::default();
    let mut terms = Terms::default();
    let mut cases =
        Cases { shared: &shared, terms: &mut terms, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    for name in ["A", "B", "C", "D", "E"] {
        cases.compare(name, ">", "1").unwrap();
    }
    for mask in 0..32 {
        assert_eq!(cases.fits(mask), cases.ways(mask).is_some());
    }
    assert!(cases.fits(15));
    assert!(!cases.fits(31));
    let test = Some("and((A)>(0),(B)>(1))".to_owned());
    assert_eq!(settled(&shared, &test, "A"), None);
    assert_eq!(settled(&shared, &test, "(2)+(3)"), Some(5.));
    assert_eq!(settled(&shared, &test, "(A)>(0)"), Some(1.));
}

#[test]
fn branch_search_rechecks_the_operator_and_the_guard_for_each_comparison() {
    let shared = Shared::default();
    let low = Some("(Width)<(Height)".into());
    let high = Some("(Width)>(Height)".into());
    for (guard, ordering, opposite) in [(low, 1., 0.), (high, 0., 1.)] {
        assert_eq!(settled(&shared, &guard, "(Width)<(Height)"), Some(ordering));
        assert_eq!(settled(&shared, &guard, "(Width)>(Height)"), Some(opposite));
        assert_eq!(settled(&shared, &guard, "(Height)>(Width)"), Some(ordering));
    }
    assert_eq!(settled(&shared, &None, "(Width)<(Height)"), None);
}

#[test]
fn branch_search_shadowing_keeps_an_unresolved_formula_in_its_original_scope() {
    let repeated = std::rc::Rc::new(std::cell::RefCell::new(Questions::default()));
    let pass = |name: &str, expression: &str| {
        let shared = Shared { questions: Some(repeated.clone()), ..Shared::default() };
        shared.list.borrow_mut().push((name.into(), expression.into()));
        settled(&shared, &None, "Value_1")
    };
    assert_eq!(pass("Value_1", "Input_height"), None);
    assert_eq!(repeated.borrow().asked.len(), 1);
    assert_eq!(pass("Value_1", "12"), Some(12.));
    assert_eq!(pass("Value_01", "12"), None);
    assert_eq!(pass("Value_1", "Input_height"), None);
}

#[test]
fn branch_search_declines_to_share_incomplete_questions() {
    let shared = Shared { questions: Some(Default::default()), ..Shared::default() };
    shared.list.borrow_mut().push(("Value_1".into(), String::new()));
    for (guard, expression) in [(None, ""), (Some(" ".into()), "(X)>(2)"), (None, "Value_1"), (None, "Value_2")] {
        let _ = settled(&shared, &guard, expression);
    }
    assert!(shared.questions.as_ref().unwrap().borrow().asked.is_empty());
}

#[test]
fn branch_search_rechecks_nested_locals_before_reusing_a_proof() {
    let repeated = std::rc::Rc::new(std::cell::RefCell::new(Questions::default()));
    let pass = |test: &str, spare: &str| {
        let shared = Shared { on: true, questions: Some(repeated.clone()), ..Shared::default() };
        assert_eq!(shared.named(test.into(), 0).unwrap(), "Value_1");
        assert_eq!(shared.named("if(Value_1,7,9)".into(), 0).unwrap(), "Value_2");
        assert_eq!(shared.named(spare.into(), 0).unwrap(), "Value_3");
        shared
    };
    let key = ("(Width)>(Height)".to_owned(), "Value_2".to_owned());
    let guard = Some(key.0.clone());
    let first = pass("(Width)>(Height)", "2");
    assert_eq!(settled(&first, &guard, "Value_2"), Some(7.));
    let same = pass("(Width)>(Height)", "4");
    assert_eq!(repeated.borrow().get(&key, &same.list.borrow()), Some(Some(7.)));
    assert_eq!(settled(&same, &guard, "Value_2"), Some(7.));
    let other = pass("(Width)<(Height)", "4");
    assert_eq!(repeated.borrow().get(&key, &other.list.borrow()), None);
    assert_eq!(settled(&other, &guard, "Value_2"), Some(9.));
}

#[test]
fn branch_search_tracks_the_guard_and_leaves_missing_locals_open() {
    let repeated = std::rc::Rc::new(std::cell::RefCell::new(Questions::default()));
    let pass = || Shared { on: true, questions: Some(repeated.clone()), ..Shared::default() };
    assert_eq!(settled(&pass(), &None, "Value_1"), None);
    assert!(repeated.borrow().asked.is_empty());
    let guard = Some("Value_1".into());
    for (sign, expected) in [(">", 1.), ("<", 0.)] {
        let current = pass();
        current.named(format!("and((Height)>(0),(Width){sign}(Height))"), 0).unwrap();
        assert_eq!(settled(&current, &guard, "(Width)>(Height)"), Some(expected));
    }
    let full = pass();
    repeated.borrow_mut().bytes = 2 << 20;
    full.named("17".into(), 0).unwrap();
    assert_eq!(settled(&full, &None, "Value_1"), Some(17.));
    assert_eq!(repeated.borrow().asked.len(), 1);
}

/// The number `formula` is wherever `test` holds, or however the inputs stand.
pub(in crate::convert) fn settled(shared: &Shared, test: &Option<String>, formula: &str) -> Option<f64> {
    if let Some(value) = numeric(formula) {
        return Some(value);
    }
    let test = test.as_deref().unwrap_or("1");
    let question = (test.to_owned(), formula.to_owned());
    if let Some(answer) = shared.settled.borrow().get(&question) {
        return *answer;
    }
    let list = shared.list.borrow();
    let answer = if let Some(saved) = shared.questions.as_ref().and_then(|q| q.borrow().get(&question, &list)) {
        saved
    } else {
        let mut terms = Terms { list: &list, incomplete: shared.questions.is_none(), ..Default::default() };
        let answer = ask(shared, &mut terms, test, formula).or_else(|| selected(shared, test, formula));
        if let Some(q) = &shared.questions {
            q.borrow_mut().keep(&question, answer, terms);
        }
        answer
    };
    shared.settled.borrow_mut().insert(question, answer);
    answer
}

#[test]
fn branch_search_placed_profile_shares_only_resolved_selector_questions_in_one_pass() {
    let mut shared = Shared { on: true, ..Default::default() };
    let mut limits = InputLimits { profile: true, ..Default::default() };
    limits.choices.insert("Input_grid".into(), vec![1., 3.]);
    limits.choices.insert("Input_side".into(), vec![0., 1.]);
    shared.use_limits(Some(limits.into()));
    assert_eq!(at_choice(&shared, &shared.list.borrow(), "Value_1", "Input_grid", 1.), None);
    assert!(shared.choice_answers.borrow().formulas.is_empty());
    let test = shared.named("(Input_grid)=(1)".into(), 0).unwrap();
    assert!(profile_choice(&shared, &test));
    let nested = shared.named(format!("if({test},1,2)"), 0).unwrap();
    assert_eq!(selector(&shared, &[&nested]).unwrap().0, "Input_grid");
    assert!(selector(&shared, &[&nested, "Input_side"]).is_none());
    assert!(selector(&shared, &["Value_01"]).is_none());
    assert_eq!(shared.choice_answers.borrow().selectors.len(), 2);
    let bytes = shared.choice_answers.borrow().bytes;
    assert!(bytes > 0);
    assert!(!excluded_by_choices(&shared, &None, &test));
    assert_eq!(at_choice(&shared, &shared.list.borrow(), &test, "Input_grid", 1.), Some(1.));
    assert_eq!(at_choice(&shared, &shared.list.borrow(), &test, "Input_grid", 3.), Some(0.));
    assert_eq!(shared.choice_answers.borrow().bytes, bytes);
    assert_eq!(at_choice(&shared, &shared.list.borrow(), &test, "Input_other", 1.), None);
    shared.use_limits(None);
    assert!(shared.choice_answers.borrow().formulas.is_empty());
    assert!(shared.choice_answers.borrow().selectors.is_empty());
    let mut wide = InputLimits { profile: true, ..Default::default() };
    for i in 0..=64 {
        wide.choices.insert(format!("Input_{i:02}"), vec![1., 2.]);
    }
    shared.use_limits(Some(wide.into()));
    assert_eq!(selector(&shared, &["Input_64"]).unwrap().0, "Input_64");
}

#[test]
fn branch_search_placed_profile_shortens_only_a_proved_list_test() {
    let mut shared = Shared::default();
    let mut limits = InputLimits { profile: true, ..Default::default() };
    limits.choices.insert("Input_grid".into(), vec![1., 3., 5.]);
    shared.use_limits(Some(limits.into()));
    let compact = |test| simple_choice(&shared, test);
    assert_eq!(compact("not(or((Input_grid)=(1),(Input_grid)=(5)))").as_deref(), Some("(Input_grid)=(3)"));
    assert_eq!(compact("or((Input_grid)=(1),(Input_grid)=(5))").as_deref(), Some("not((Input_grid)=(3))"));
    assert_eq!(compact("(Input_grid)=(7)").as_deref(), Some("0"));
    assert!(compact("(Input_grid)=(1)").is_none());
    assert!(compact("if((Input_grid)=(1),Other,0)").is_none());
}

#[test]
fn branch_search_placed_profile_requires_one_answer_for_every_admitted_selection() {
    let mut shared = Shared::default();
    let mut limits = InputLimits { profile: true, ..Default::default() };
    limits.choices.insert("Input_shape".into(), vec![1., 2., 4.]);
    shared.use_limits(Some(limits.into()));
    let guard = Some("or((Input_shape)=(2),(Input_shape)=(8))".to_owned());
    let stack = "(if((Input_shape)=(2),1,0))+(1)";
    assert_eq!(settled(&shared, &guard, stack), Some(2.));
    assert_eq!(settled(&shared, &None, stack), None);
    assert_eq!(settled(&shared, &guard, "Other"), None);
    assert_eq!(settled(&Shared::default(), &guard, stack), None);
}
