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

struct Cases<'a> {
    shared: &'a Shared,
    nodes: Vec<Node>,
    /// Whether each comes to a number however the inputs stand, and which of them it asks.
    tells: Vec<(bool, u64)>,
    /// The least and the most each can be, whatever the inputs.
    spans: Vec<Span>,
    named: BTreeMap<String, usize>,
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

impl Cases<'_> {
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

    /// The formula of a shared result.
    fn shared(&self, name: &str) -> Option<String> {
        let n: usize = name.strip_prefix("Value_")?.parse().ok()?;
        self.shared.list.borrow().get(n.checked_sub(1)?).filter(|(own, _)| own == name).map(|(_, formula)| formula.clone())
    }

    /// What `arm` can be where `test` holds, or where it does not. A choice that keeps something in bounds asks of the thing itself.
    fn bound(&mut self, test: &str, arm: &str, holds: bool, depth: usize) -> Option<Span> {
        let formula = self.shared(bare(test));
        let (a, op, b) = algebra::sides(bare(formula.as_deref().unwrap_or(test)))?;
        let (own, other) = [(a, b), (b, a)].into_iter().find(|(own, _)| bare(own) == bare(arm) && number(own).is_err())?;
        let other = self.node(other, depth + 1)?;
        let (least, most) = self.spans[other];
        let below = matches!(op, "<" | "<=") == holds;
        matches!(op, "<" | "<=" | ">" | ">=").then_some(())?;
        Some(if below == (bare(own) == bare(a)) { (f64::NEG_INFINITY, most) } else { (least, f64::INFINITY) })
    }

    /// `a op b`, where the inputs have a say in it.
    fn compare(&mut self, a: &str, op: &str, b: &str) -> Option<usize> {
        if let Some(apart) = algebra::together(a, -1., b) {
            return self.push(Node::Number(compared(op, false)?(apart, 0.)));
        }
        let (part, level, over) = algebra::against(a, b)?;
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
    fn test(&mut self, text: &str, depth: usize) -> Option<usize> {
        let node = self.node(text, depth)?;
        match apart("<>", self.spans[node], (0., 0.)) {
            _ if self.tells[node].0 => Some(node),
            Some(x) => self.push(Node::Number(x)),
            None => self.compare(text, "<>", "0"),
        }
    }

    fn node(&mut self, text: &str, depth: usize) -> Option<usize> {
        if let Ok(x) = number(text) {
            return self.push(Node::Number(x));
        }
        if depth > 128 {
            return None;
        }
        if let Some(inner) = algebra::inner(text) {
            return self.node(inner, depth + 1);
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
                op if told => self.push(Node::Two(compared(op, false)?, x, y)),
                op => self.compare(a, op, b),
            };
        }
        if let Some((a, times)) = algebra::power(text) {
            let (a, Ok(times)) = (self.node(a, depth + 1)?, number(times)) else { return self.push(Node::Open) };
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
                    self.push(Node::Two(|x, _| f64::from(x == 0.), a, a))
                }
                ("and" | "or", [first, rest @ ..]) => {
                    let mut all = self.test(first, depth + 1)?;
                    for part in rest {
                        let part = self.test(part, depth + 1)?;
                        let both = Node::Two(|x, y| f64::from(x != 0. && y != 0.), all, part);
                        let one = Node::Two(|x, y| f64::from(x != 0. || y != 0.), all, part);
                        all = self.push(if call == "and" { both } else { one })?;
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
        if let Some(node) = self.named.get(text) {
            return Some(*node);
        }
        let node = match self.shared(text) {
            Some(formula) => self.node(&formula, depth + 1)?,
            None => self.push(Node::Open)?,
        };
        self.named.insert(text.to_owned(), node);
        Some(node)
    }

    /// What `test` is all of.
    fn all_of(&self, test: &str, depth: usize, found: &mut Vec<String>) {
        if let Some(parts) = test.strip_prefix("and(").and_then(|test| test.strip_suffix(')'))
            && let Ok(parts) = arguments(parts)
        {
            return parts.iter().for_each(|part| self.all_of(part, depth, found));
        }
        let formula = self.shared.list.borrow().iter().find(|(name, _)| name == test).map(|(_, formula)| formula.clone());
        match formula {
            Some(formula) if depth < 128 && formula.starts_with("and(") => self.all_of(&formula, depth + 1, found),
            _ => found.push(test.to_owned()),
        }
    }

    /// Where the inputs of `asked` may stand: on each level, between two, and past the last.
    fn ways(&self, asked: u64) -> Option<Vec<(usize, Vec<f64>)>> {
        let mut count = 1usize;
        let mut ways = Vec::new();
        for (i, (_, levels)) in self.inputs.iter().enumerate().filter(|(i, _)| asked & (1 << i) != 0) {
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

    /// Every node's number where the inputs stand `at`.
    fn values(&self, at: &[f64]) -> Vec<Option<f64>> {
        let mut values: Vec<Option<f64>> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let value = match node {
                Node::Number(x) => Some(*x),
                Node::Open => None,
                Node::Input(i, f, level) => Some(f(at[*i], *level)),
                Node::Two(f, a, b) => values[*a].zip(values[*b]).map(|(a, b)| f(a, b)),
                Node::If([test, a, b]) => values[*test].and_then(|x| if x != 0. { values[*a] } else { values[*b] }),
            };
            values.push(value.filter(|x| x.is_finite()));
        }
        values
    }
}

fn ask(shared: &Shared, test: &str, formula: &str) -> Option<f64> {
    let mut cases = Cases { shared, nodes: vec![], tells: vec![], spans: vec![], named: BTreeMap::new(), inputs: vec![] };
    let asked = cases.node(formula, 0)?;
    let mut inputs = cases.tells[asked].1;
    let mut parts = Vec::new();
    cases.all_of(test, 0, &mut parts);
    let mut parts: Vec<usize> = parts.iter().filter_map(|part| cases.test(part, 0)).collect();
    // What has nothing to do with the formula says nothing of it, and what would take too many ways is left out.
    let mut known = Vec::new();
    while let Some(i) =
        parts.iter().position(|part| cases.tells[*part].1 & inputs != 0 && cases.ways(inputs | cases.tells[*part].1).is_some())
    {
        let part = parts.swap_remove(i);
        inputs |= cases.tells[part].1;
        known.push(part);
    }
    let ways = cases.ways(inputs)?;
    let mut at = vec![0.; cases.inputs.len()];
    let mut found = None;
    for mut way in 0..ways.iter().map(|(_, at)| at.len()).product() {
        for (i, places) in &ways {
            at[*i] = places[way % places.len()];
            way /= places.len();
        }
        let values = cases.values(&at);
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

/// The number `formula` is wherever `test` holds, or however the inputs stand.
pub(in crate::convert) fn settled(shared: &Shared, test: &Option<String>, formula: &str) -> Option<f64> {
    let test = test.as_deref().unwrap_or("1");
    let question = (test.to_owned(), formula.to_owned());
    if let Some(answer) = shared.settled.borrow().get(&question) {
        return *answer;
    }
    let answer = ask(shared, test, formula);
    shared.settled.borrow_mut().insert(question, answer);
    answer
}
