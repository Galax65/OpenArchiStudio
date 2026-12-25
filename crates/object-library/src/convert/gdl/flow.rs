//! Bounded control flow. Static labels belong to one script section.
use super::*;
use expr::{expr, key};
use faces::Faces;
use queue::Buffer;

pub(super) type Lines = [(usize, String)];
type Stack = Vec<Frame>;
/// Coordinates that differ by input: the test each stack holds under. The
/// tests exclude each other and cover every input. Empty for a single stack.
type Paths = Vec<(String, Stack)>;

/// What the inputs that came to the end of a block do next.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Run,
    End,
    Return,
}

/// How a block was left, and the inputs a branch inside had already taken to
/// the end of the script or back out of the subroutine.
pub(super) struct Exit {
    next: Next,
    dead: Option<String>,
    back: Option<String>,
}

impl Exit {
    /// Whether every input goes on after it.
    pub(super) fn runs(&self) -> bool {
        self.next == Next::Run && self.dead.is_none() && self.back.is_none()
    }

    /// The arm that runs under `test`, as its enclosing block sees it: the
    /// inputs that ended, and those that returned.
    fn under(&self, shared: &Shared, test: &str) -> Result<[Option<String>; 2]> {
        let part = |own: &Option<String>, all: Next, other: &Option<String>| -> Result<Option<String>> {
            match (own, other) {
                (_, None) if self.next == all => Ok(Some(test.to_owned())),
                (_, Some(other)) if self.next == all => guard(shared, &Some(test.to_owned()), &negated(other)),
                (Some(own), _) => guard(shared, &Some(test.to_owned()), own),
                (None, _) => Ok(None),
            }
        };
        Ok([part(&self.dead, Next::End, &self.back)?, part(&self.back, Next::Return, &self.dead)?])
    }
}

/// A group that has begun, and what stands aside until it ends.
struct Open {
    name: String,
    offsets: Stack,
    paths: Paths,
    cuts: Vec<Cut>,
    inherited: usize,
    forms: Value,
}

/// What a script has when some inputs leave it early.
#[derive(PartialEq)]
pub(super) struct State {
    vars: BTreeMap<String, String>,
    stacks: (Stack, Paths),
    cuts: Vec<Cut>,
    buffer: Buffer,
    faces: Faces,
    surface: String,
}

/// A script taken apart, as every run of it reads it.
pub(in crate::convert) struct Program {
    lines: std::sync::Arc<Lines>,
    labels: std::rc::Rc<BTreeMap<String, usize>>,
    counted: bool,
}

impl Program {
    pub(super) fn read(source: &str) -> Result<Self> {
        let lines: std::sync::Arc<Lines> = lines(source)?.into();
        let mut labels = BTreeMap::new();
        for (i, (_, code)) in lines.iter().enumerate() {
            if let Some(name) = code.strip_prefix('\0')
                && labels.insert(name.to_owned(), i + 1).is_some()
            {
                return Err("duplicate script label".into());
            }
        }
        Ok(Self { lines, labels: labels.into(), counted: source.to_ascii_lowercase().contains("ntr") })
    }
}

/// The macros a part calls and their scripts taken apart, kept from one attempt at it to the next.
#[derive(Default)]
pub(in crate::convert) struct Loaded {
    pub(super) macros: std::cell::RefCell<BTreeMap<MacroKey, LoadedMacro>>,
    pub(super) bytes: std::cell::Cell<usize>,
    programs: std::cell::RefCell<BTreeMap<(String, String), std::rc::Rc<Program>>>,
    /// Every name its scripts and their macros say.
    pub(in crate::convert) words: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// What its parameter script comes to the part's own values of.
    pub(super) settled: std::cell::RefCell<Option<std::collections::BTreeSet<String>>>,
}

impl Loaded {
    pub(super) fn program(&self, path: &str, section: &str, source: &str) -> Result<std::rc::Rc<Program>> {
        let key = (path.to_owned(), section.to_owned());
        if let Some(known) = self.programs.borrow().get(&key) {
            return Ok(known.clone());
        }
        let program = std::rc::Rc::new(Program::read(source)?);
        self.words.borrow_mut().extend(crate::convert::words(source).map(str::to_lowercase));
        self.programs.borrow_mut().insert(key, program.clone());
        Ok(program)
    }
}

fn label(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 128 {
        return Err("invalid label".into());
    }
    if name.bytes().all(|c| c.is_ascii_digit()) {
        return Ok(name.to_owned());
    }
    string(name)
}

pub(super) fn lines(source: &str) -> Result<Vec<(usize, String)>> {
    let mut result = Vec::new();
    // Where a line that says what its ELSE does has ended.
    let mut short: Vec<usize> = Vec::new();
    let mut code = String::new();
    let mut first = 0;
    for (i, line) in source.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
        if line.len() > 1 << 16 || line.contains('\0') || result.len() > 1 << 17 {
            return Err("source complexity limit".into());
        }
        let mut quote = None;
        let mut start = 0;
        let mut statements = Vec::new();
        let mut last = line.len();
        for (n, c) in line.char_indices() {
            if quote == Some(c) {
                quote = None
            } else if quote.is_none() {
                if c == '!' {
                    last = n;
                    break;
                }
                if c == ':' {
                    let segment = &line[start..n];
                    if code.is_empty()
                        && let Ok(target) = label(segment)
                    {
                        result.push((i + 1, format!("\0{target}")));
                    } else {
                        statements.push(segment);
                    }
                    start = n + 1;
                }
                if matches!(c, '"' | '\'' | '\u{60}') && !unit_suffix(line, n, c) {
                    quote = Some(c)
                }
            }
        }
        statements.push(&line[start..last]);
        for statement in statements {
            let text = statement.trim();
            if text.is_empty() {
                continue;
            }
            if code.is_empty() {
                first = i + 1
            }
            code.push_str(text);
            if code.len() > 1 << 18 {
                return Err("statement length limit".into());
            }
            if code.ends_with('\\') {
                code.pop();
                code.push(' ');
                continue;
            }
            if code.ends_with(',') {
                continue;
            }
            if op(&code) == "let" {
                code.drain(..4);
            }
            let inline = op(&code) == "else" && code.trim_end().len() > 4;
            if inline {
                result.push((first, "else".to_owned()));
                code = code[4..].trim_start().to_owned();
            }
            let lower = code.to_ascii_lowercase();
            if op(&lower) == "if" {
                // Compact conditional jumps also allow IF condition THEN 100,
                // or GOTO/GOSUB in place of THEN. Ignore quoted keywords.
                let then = word(&lower, "then");
                let jump = word(&lower, "goto").or_else(|| word(&lower, "gosub"));
                if let Some(pos) = then.or(jump) {
                    let start = pos + if then.is_some() { 4 } else { 0 };
                    if !code[start..].trim().is_empty() {
                        result.push((first, format!("{}then", &code[..pos])));
                        let split = word(&lower[start..], "else").map(|offset| start + offset);
                        let yes = code[start..split.unwrap_or(code.len())].trim();
                        result.push((first, inline_statement(yes)?));
                        if let Some(mid) = split {
                            result.push((first, "else".into()));
                            result.push((first, inline_statement(code[mid + 4..].trim())?));
                        }
                        result.push((first, "endif".into()));
                        code.clear();
                        if inline {
                            short.push(result.len());
                        }
                        continue;
                    }
                }
            }
            result.push((first, std::mem::take(&mut code)));
            if inline {
                short.push(result.len());
            }
        }
    }
    // The end of a script ends its last list.
    let code = code.trim_end_matches([',', ' ', '\t']);
    if !code.is_empty() {
        result.push((first, code.to_owned()));
    }
    // One line of ELSE may end its condition without a word. It does so where the conditions don't come out even otherwise.
    if !short.is_empty() && !even(&result) {
        let mut closed = result.clone();
        for at in short.into_iter().rev() {
            if closed.get(at).is_none_or(|(_, code)| op(code) != "endif") {
                let line = closed[at - 1].0;
                closed.insert(at, (line, "endif".into()));
            }
        }
        if even(&closed) {
            return Ok(closed);
        }
    }
    Ok(result)
}

/// Whether each condition and each loop has its end.
fn even(lines: &Lines) -> bool {
    let mut stack = Vec::new();
    for (_, code) in lines {
        match op(code).as_str() {
            name @ ("if" | "for" | "repeat" | "do") => stack.push(name.to_owned()),
            "while" if opens(code) => stack.push("while".into()),
            "endif" if stack.pop().as_deref() != Some("if") => return false,
            "next" if stack.pop().as_deref() != Some("for") => return false,
            "endwhile" if stack.pop().as_deref() != Some("while") => return false,
            "while" if stack.pop().as_deref() != Some("do") => return false,
            "until" if stack.pop().as_deref() != Some("repeat") => return false,
            _ => {}
        }
    }
    stack.is_empty()
}

fn inline_statement(code: &str) -> Result<String> {
    if code.is_empty() {
        return Err("empty inline branch".into());
    }
    Ok(if label(code).is_ok() { format!("goto {code}") } else { code.to_owned() })
}

/// Whether this ends with a number, which a keyword may follow at once.
fn counted(before: &str) -> bool {
    let rest = before.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    rest.len() < before.len() && !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_')
}

fn word(lower: &str, keyword: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in lower.char_indices() {
        if quote == Some(c) {
            quote = None
        } else if quote.is_none() {
            if matches!(c, '"' | '\'' | '\u{60}') && !unit_suffix(lower, i, c) {
                quote = Some(c)
            } else if lower[i..].starts_with(keyword)
                && (lower[..i].ends_with(|c: char| c.is_whitespace() || c == ')') || keyword == "then" && counted(&lower[..i]))
                && (i + keyword.len() == lower.len() || lower[i + keyword.len()..].starts_with(char::is_whitespace))
            {
                return Some(i);
            }
        }
    }
    None
}

fn op(code: &str) -> String {
    code.split([' ', '\t', '(', '-', '+']).next().unwrap_or_default().to_ascii_lowercase()
}

/// Where in `after`, outside anything it opens, the label is that `code` jumps to.
fn forward(after: &Lines, code: &str) -> Option<usize> {
    let target = label(code.get(4..).filter(|_| op(code) == "goto")?).ok()?;
    let mut depth = 0_usize;
    for (i, (_, code)) in after.iter().enumerate() {
        if depth == 0 && code.strip_prefix('\0') == Some(target.as_str()) {
            return Some(i);
        }
        match op(code).as_str() {
            "if" | "for" | "repeat" | "do" => depth += 1,
            "while" if opens(code) => depth += 1,
            "endif" | "next" | "endwhile" | "while" | "until" => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

/// The lines from a condition or a loop up to a label further down, when anything nested in them jumps there, and where
/// the label is in `rest`. Such a jump comes to the end of these lines as a RETURN does. One jump that ends an arm of
/// this very condition needs no such care.
fn passed(line: usize, code: &str, rest: &Lines) -> Option<(Vec<(usize, String)>, usize)> {
    let name = op(code);
    if !matches!(name.as_str(), "if" | "for" | "while" | "do" | "repeat") {
        return None;
    }
    let (i, alt) = end(rest, &name).ok()?;
    let (body, after) = (&rest[..i], &rest[i + 1..]);
    let mut jumps = body.iter().enumerate().filter_map(|(j, (_, code))| Some((j, forward(after, code)?)));
    let (first, at) = jumps.next()?;
    let own = name == "if" && (first + 1 == i || alt == Some(first + 1));
    let target = after[at].1.clone();
    let leaves = |code: &str| forward(&after[at..=at], code).is_some();
    if own && !after[..at].iter().any(|(_, code)| leaves(code)) && jumps.next().is_none() {
        return None;
    }
    let mut lines = vec![(line, code.to_owned())];
    for (line, code) in rest[..i + 1 + at].iter() {
        if op(code) == "return" || *code == target {
            return None;
        }
        lines.push((*line, if leaves(code) { "return".to_owned() } else { code.clone() }));
    }
    lines.push((after[at].0, "return".to_owned()));
    Some((lines, i + 1 + at))
}

/// Whether a WHILE begins a loop, not ends one.
fn opens(code: &str) -> bool {
    code.to_ascii_lowercase().strip_suffix("do").is_some_and(|head| head.ends_with(|c: char| c.is_whitespace() || c == ')'))
}

fn end(lines: &Lines, block: &str) -> Result<(usize, Option<usize>)> {
    let mut stack = vec![block.to_string()];
    let mut alt = None;
    for (i, (_, s)) in lines.iter().enumerate() {
        match op(s).as_str() {
            name @ ("if" | "for" | "repeat" | "do") => stack.push(name.to_owned()),
            "while" if opens(s) => stack.push("while".into()),
            "else" if stack.len() == 1 && (block != "if" || alt.replace(i).is_some()) => {
                return Err("unexpected else".into());
            }
            close @ ("endif" | "next" | "endwhile" | "while" | "until") => {
                let expected = match close {
                    "next" => "for",
                    "while" => "do",
                    "until" => "repeat",
                    _ => &close[3..],
                };
                if stack.pop().as_deref() != Some(expected) {
                    return Err("unmatched control statement".into());
                }
                if stack.is_empty() {
                    return Ok((i, alt));
                }
            }
            _ => {}
        }
    }
    Err(format!("unterminated {block}"))
}

pub(super) fn guard(shared: &Shared, parent: &Option<String>, cond: &str) -> Result<Option<String>> {
    let test = match parent {
        Some(p) => format!("and({p},{cond})"),
        None => cond.into(),
    };
    shared.keep(test).map(Some)
}

pub(super) fn negated(test: &str) -> String {
    format!("not({test})")
}

fn finite(n: f64) -> Result<f64> {
    if n.is_finite() { Ok(n) } else { Err("non-finite loop bound".into()) }
}

/// `guard`, made inside `outer`, without repeating it.
fn relative(outer: &Option<String>, guard: &str) -> String {
    let Some(outer) = outer else { return guard.to_owned() };
    let head = format!("and({outer},");
    let Some(at) = guard.find(&head).filter(|&at| "and(".repeat(at / 4) == guard[..at]) else { return guard.to_owned() };
    let mut depth = 0;
    for (i, c) in guard.char_indices().skip_while(|(i, _)| *i < at + 3) {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if depth == 0 {
            return format!("{}{}{}", &guard[..at], &guard[at + head.len()..i], &guard[i + 1..]);
        }
    }
    guard.to_owned()
}

/// Both tests at once, without repeating one made inside the other.
pub(super) fn both(shared: &Shared, a: &Option<String>, b: &Option<String>) -> Result<Option<String>> {
    let inside = |outer: &Option<String>, test: &String| outer.as_ref() == Some(test) || relative(outer, test) != *test;
    match (a, b) {
        (None, one) | (one, None) => Ok(one.clone()),
        (Some(x), Some(_)) if inside(b, x) => Ok(a.clone()),
        (Some(_), Some(y)) if inside(a, y) => Ok(b.clone()),
        (_, Some(y)) => guard(shared, a, y),
    }
}

fn either(shared: &Shared, a: Option<String>, b: Option<String>) -> Result<Option<String>> {
    match (a, b) {
        (Some(a), Some(b)) => shared.keep(format!("or({a},{b})")).map(Some),
        (a, b) => Ok(a.or(b)),
    }
}

/// Paths that came to the same coordinates are one again.
fn collapse(shared: &Shared, paths: Paths) -> Result<(Stack, Paths)> {
    let mut joined: Paths = Vec::new();
    for (test, mut stack) in paths {
        stack.iter_mut().try_for_each(|frame| frame.share(shared))?;
        match joined.iter_mut().find(|(_, other)| *other == stack) {
            Some((known, _)) => *known = shared.keep(format!("or({known},{test})"))?,
            None => joined.push((test, stack)),
        }
    }
    if joined.len() > 8 {
        return Err("conditional coordinate limit".into());
    }
    let stack = joined.first().ok_or("coordinate stack")?.1.clone();
    if joined.len() == 1 {
        joined.clear();
    }
    Ok((stack, joined))
}

/// One stack where the arms only moved, a path for each otherwise.
fn join_stacks(shared: &Shared, test: &str, yes: (Stack, Paths), no: (Stack, Paths)) -> Result<(Stack, Paths)> {
    if yes.1.is_empty() && no.1.is_empty() && yes.0.len() == no.0.len() {
        let moved: Option<Stack> = yes.0.iter().zip(&no.0).map(|(a, b)| a.or_moved(test, b)).collect();
        if let Some(mut stack) = moved {
            stack.iter_mut().try_for_each(|frame| frame.share(shared))?;
            return Ok((stack, Vec::new()));
        }
    }
    let mut paths = Vec::new();
    for (test, (stack, inner)) in [(test.to_owned(), yes), (negated(test), no)] {
        if inner.is_empty() {
            paths.push((test, stack));
            continue;
        }
        for (own, stack) in inner {
            paths.push((shared.keep(format!("and({test},{own})"))?, stack));
        }
    }
    collapse(shared, paths)
}

pub(super) struct Scope<'a> {
    pub(super) entry: &'a Entry,
    pub(super) in_master: bool,
    pub(super) role: &'a str,
    pub(super) offsets: Stack,
    paths: Paths,
    pub(super) inherited_cuts: usize,
    pub(super) parameters: Vec<String>,
    pub(super) returned: Vec<Binding>,
    pub(super) buffer: Buffer,
    pub(super) faces: Faces,
    groups: BTreeMap<String, Vec<Value>>,
    /// The group being described, which may begin under one condition and end under another.
    open: Option<Open>,
    /// Under what test the master script ended early, and its variables then.
    exits: Vec<(String, BTreeMap<String, String>)>,
    outer: Option<String>,
    /// What each way out of this section returns.
    results: Vec<(String, Vec<Binding>)>,
    /// The guard the running subroutine was entered under, and what the
    /// inputs that left it early had.
    called: Option<String>,
    returns: Vec<(String, State)>,
    labels: std::rc::Rc<BTreeMap<String, usize>>,
    lines: std::sync::Arc<Lines>,
    /// The labels and lines of the master script, whose subroutines the view's own may call.
    shared: (std::rc::Rc<BTreeMap<String, usize>>, std::sync::Arc<Lines>),
    /// The script asks how many axes stand on the stack.
    counted: bool,
}

impl<'a> Scope<'a> {
    pub(super) fn new(entry: &'a Entry, role: &'a str, origin: Frame) -> Self {
        Self {
            entry,
            role,
            offsets: vec![origin],
            paths: Vec::new(),
            inherited_cuts: 0,
            in_master: false,
            parameters: Vec::new(),
            returned: Vec::new(),
            buffer: Default::default(),
            faces: Faces::default(),
            groups: BTreeMap::new(),
            open: None,
            exits: Vec::new(),
            outer: None,
            results: Vec::new(),
            called: None,
            returns: Vec::new(),
            labels: Default::default(),
            lines: Default::default(),
            shared: Default::default(),
            counted: false,
        }
    }
}

fn group_name(b: &Builder, raw: &str) -> Result<String> {
    let name = string(&expr::rhs(b, raw.trim())?)?;
    if !expr::settled(b, &name) {
        return Err("group the inputs choose".into());
    }
    if name.is_empty() || name.len() > 256 {
        return Err("invalid group name".into());
    }
    Ok(name)
}

/// A call that makes one group of others: its name and what it is given.
pub(super) fn group_call(source: &str) -> Option<(String, &str)> {
    let (op, inner) = source.trim().strip_suffix(')')?.split_once('(')?;
    let op = op.trim().to_ascii_lowercase();
    if op.is_empty() {
        return group_call(inner);
    }
    let name = op.split_once('{').map_or(op.as_str(), |(name, _)| name);
    let known = ["addgroup", "subgroup", "isectgroup", "isectlines", "sweepgroup", "creategroupwithmaterial"].contains(&name);
    known.then(|| (name.to_owned(), inner))
}

impl Scope<'_> {
    /// Each view's script runs after the master, whichever way it ended. A
    /// cut with no CUTEND lasts to the end.
    fn leave(&mut self, b: &mut Builder) -> Result<()> {
        self.faces.finish(b)?;
        if self.open.is_some() {
            return Err("unfinished group".into());
        }
        while b.cuts.len() > self.inherited_cuts
            && let Some(cut) = b.cuts.pop()
        {
            cut.close(b)?;
        }
        if self.in_master
            && b.guard != self.outer
            && let Some(test) = &b.guard
        {
            if self.exits.len() >= 16 {
                return Err("conditional end limit".into());
            }
            self.exits.push((test.clone(), b.vars.values.clone()));
        }
        Ok(())
    }

    /// End the open group, whatever happened inside, and give its solids.
    fn shut(&mut self, b: &mut Builder) -> Result<Value> {
        let mut result = std::mem::take(&mut self.faces).finish(b);
        while let Some(cut) = b.cuts.pop() {
            result = result.and_then(|()| cut.close(b));
        }
        let Some(open) = self.open.take() else { return Err("no group to end".into()) };
        let shapes = std::mem::replace(&mut b.data["forms"], open.forms);
        (self.offsets, self.paths) = (open.offsets, open.paths);
        b.cuts = open.cuts;
        self.inherited_cuts = open.inherited;
        result.map(|()| shapes)
    }

    /// How much this section has set aside for later: groups, ways out and what they return.
    pub(super) fn kept(&self) -> [usize; 6] {
        [self.groups.len(), self.exits.len(), self.results.len(), self.returns.len(), self.returned.len(), usize::from(self.open.is_some())]
    }

    /// Stand where `state` was taken, with its variables.
    pub(super) fn restore(&mut self, b: &mut Builder, state: State) {
        b.vars.values = state.vars;
        (self.offsets, self.paths) = state.stacks;
        b.cuts = state.cuts;
        self.buffer = state.buffer;
        self.faces = state.faces;
        b.surface = state.surface;
    }

    /// Where the next body would stand and how it would look.
    pub(super) fn place(&self, b: &Builder) -> ((Stack, Paths), Vec<Cut>, Faces, String) {
        ((self.offsets.clone(), self.paths.clone()), b.cuts.clone(), self.faces.clone(), b.surface.clone())
    }

    pub(super) fn state(&self, b: &Builder) -> State {
        State {
            vars: b.vars.values.clone(),
            stacks: (self.offsets.clone(), self.paths.clone()),
            cuts: b.cuts.clone(),
            buffer: self.buffer.clone(),
            faces: self.faces.clone(),
            surface: b.surface.clone(),
        }
    }

    /// Go on with what `early` left where `test` holds.
    fn rejoin(&mut self, b: &mut Builder, test: &str, early: State) -> Result<()> {
        if self.faces != early.faces {
            return Err("conditional state change".into());
        }
        b.surface = b.shared.tint(test, early.surface, std::mem::take(&mut b.surface));
        let now = std::mem::take(&mut b.cuts);
        b.cuts = cut::join(b, usize::MAX, early.cuts, now).ok_or("conditional cutting plane")?;
        let now = (std::mem::take(&mut self.offsets), std::mem::take(&mut self.paths));
        (self.offsets, self.paths) = join_stacks(&b.shared, test, early.stacks, now)?;
        self.buffer = Buffer::join(&b.shared, test, early.buffer, std::mem::take(&mut self.buffer))?;
        b.vars.rejoin(&b.shared, test, &early.vars);
        Ok(())
    }

    /// The solids of a group expression and the voids that cut them, apart
    /// from any other use of the same groups.
    fn group(&self, b: &mut Builder, source: &str, depth: u8) -> Result<Vec<Value>> {
        let Some((op, inner)) = group_call(source) else {
            let forms = self.groups.get(&group_name(b, source)?).ok_or("unknown group")?.clone();
            return cut::apart(b, forms);
        };
        let args = arguments(inner)?;
        let ([first, second, ..], "addgroup" | "subgroup" | "isectgroup") = (args.as_slice(), op.as_str()) else {
            return Err(format!("unsupported {op}"));
        };
        if depth > 16 {
            return Err("group nesting limit".into());
        }
        let (mut forms, others) = (self.group(b, first, depth + 1)?, self.group(b, second, depth + 1)?);
        if forms.len() + others.len() > 1024 {
            return Err("group limit".into());
        }
        if op == "addgroup" {
            forms.extend(others);
            return Ok(forms);
        }
        let made = if op == "subgroup" { cut::difference(b, forms, others) } else { cut::common(b, forms, others) }?;
        if made.len() > 1024 { Err("group limit".into()) } else { Ok(made) }
    }

    /// Keep what a group expression makes, for a variable to name.
    pub(super) fn keep_group(&mut self, b: &mut Builder, source: &str) -> Result<String> {
        if self.groups.len() >= 1024 {
            return Err("group limit".into());
        }
        let forms = self.group(b, source, 0)?;
        let name = format!("\u{1}{}", self.groups.len());
        self.groups.insert(name.clone(), forms);
        Ok(name)
    }

    fn place_group(&self, b: &mut Builder, source: &str) -> Result<()> {
        let forms = self.group(b, source, 0)?;
        let count = b.data["forms"].as_array().ok_or("missing forms")?.len();
        let frame = self.offsets.last().ok_or("coordinate stack")?;
        let outer = b.guard.clone();
        let result = forms.iter().try_for_each(|form| {
            b.step()?;
            let placed = frame.place(form)?;
            b.guard = both(&b.shared, &placed["visible"].as_str().map(str::to_owned), &outer)?;
            b.push("forms", placed)
        });
        b.guard = outer;
        if result.is_err() {
            b.data["forms"].as_array_mut().ok_or("missing forms")?.truncate(count);
        }
        result
    }

    /// Empty a group for the inputs that are here.
    fn kill_group(&mut self, b: &Builder, source: &str) -> Result<()> {
        let forms = self.groups.get_mut(&group_name(b, source)?).ok_or("unknown group")?;
        let mut kept = Vec::new();
        for mut form in std::mem::take(forms) {
            let own = form["visible"].as_str().map(str::to_owned);
            let Some(test) = b.guard.as_ref().filter(|_| both(&b.shared, &own, &b.guard).ok() != Some(own.clone())) else { continue };
            form["visible"] = json!(both(&b.shared, &own, &Some(negated(test)))?);
            kept.push(form);
        }
        *forms = kept;
        Ok(())
    }
}

/// A variable of one number, or a place of a list.
fn plain(key: &str, value: &str) -> bool {
    !key.contains([':', '.']) && !value.starts_with(['"', '\u{1}'])
}

/// The surface of a number that has one or none in either case.
fn surfaces(test: &str, yes: Option<&String>, no: Option<&String>) -> String {
    let or = |surface: Option<&String>| surface.map_or("0", String::as_str).to_owned();
    format!("if({test},{},{})", or(yes), or(no))
}

/// Two texts to show, neither of them the name of a group.
pub(super) fn worded(key: &str, a: &str, b: &str) -> bool {
    key.starts_with("string:") && ![a, b].iter().any(|text| text.starts_with('\u{1}'))
}

/// What a macro returns, whichever way out its inputs take.
fn join_results(shared: &Shared, test: &str, yes: Vec<Binding>, no: Vec<Binding>) -> Result<Vec<Binding>> {
    let count = yes.len().max(no.len());
    let padded = |v: Vec<Binding>| v.into_iter().chain(std::iter::repeat_with(|| Binding::Number("0".into()))).take(count);
    padded(yes).zip(padded(no)).map(|(a, b)| cells::either(shared, test, a, b)).collect()
}

pub(super) type Changes = BTreeMap<String, Option<String>>;

impl Variables {
    /// Restore the incoming state in place and keep only the writes from
    /// this arm. The enclosing arm sees the eventual joined result once.
    pub(super) fn open_branch(&mut self) {
        self.branches.push(Changes::new());
    }

    pub(super) fn apply(&mut self, changes: Changes) {
        for (key, value) in changes {
            match value {
                Some(value) => self.insert(key, value),
                None => {
                    self.remove(&key);
                }
            }
        }
    }

    pub(super) fn finish_branch(&mut self) -> Result<Changes> {
        let mut writes = self.branches.pop().ok_or("missing conditional scope")?;
        if writes.len() > 512 {
            return Err("conditional write limit".into());
        }
        for (name, value) in &mut writes {
            *value = match value.take() {
                Some(saved) => self.values.insert(name.clone(), saved),
                None => self.values.remove(name),
            };
        }
        Ok(writes)
    }

    /// Take the variables of the inputs that left early, where `test` holds.
    /// One that differs in more than a number is not safe to read.
    fn rejoin(&mut self, shared: &Shared, test: &str, early: &BTreeMap<String, String>) {
        let only = early.keys().filter(|key| !self.contains_key(*key)).chain(self.keys().filter(|key| !early.contains_key(*key)));
        let lengths = cells::uneven(shared, test, only.cloned(), [early, &self.values]).unwrap_or_default();
        for key in early.keys().chain(self.values.keys()).cloned().collect::<BTreeSet<_>>() {
            let joined = match (early.get(&key), self.get(&key)) {
                (a, now) if a == now => continue,
                (a, now) if key.starts_with(SURFACE) => shared.keep(surfaces(test, a, now)).ok(),
                (a, now) if key.starts_with(cells::OPEN) => a.or(now).cloned(),
                (Some(a), Some(now)) if worded(&key, a, now) => Some(expr::chosen(test)),
                (Some(a), Some(now)) if !key.starts_with("array:") && !key.starts_with("string:") => {
                    shared.keep(format!("if({test},{a},{now})")).ok()
                }
                _ => None,
            };
            match joined {
                Some(value) => self.insert(key, value),
                None => {
                    self.remove(&key);
                    if !key.starts_with(SURFACE) {
                        self.known.insert(key);
                    }
                }
            }
        }
        for (list, length) in lengths {
            self.insert(list, length);
        }
    }

    pub(super) fn join_branches(&mut self, shared: &Shared, test: &str, yes: Changes, no: Changes) -> Result<()> {
        let listed = |changes: &Changes| changes.iter().any(|(key, value)| key.contains('[') && value.is_some() != self.contains_key(key));
        let lengths = if listed(&yes) || listed(&no) {
            let after = |changes: &Changes| {
                let mut vars = self.values.clone();
                for (key, value) in changes {
                    match value {
                        Some(value) => vars.insert(key.clone(), value.clone()),
                        None => vars.remove(key),
                    };
                }
                vars
            };
            cells::uneven(shared, test, yes.keys().chain(no.keys()).cloned(), [&after(&yes), &after(&no)])?
        } else {
            Vec::new()
        };
        // A text in one arm and nothing in the other, where an unset name stands for an empty one.
        let after = |changes: &Changes, key: &str| changes.get(key).map_or_else(|| self.get(key).cloned(), Clone::clone);
        let mut texts = BTreeMap::new();
        for key in yes.keys().chain(no.keys()) {
            let Some(name) = key.strip_prefix("string:") else { continue };
            let (text, other) = match (after(&yes, key), after(&no, key)) {
                (Some(text), None) => (text, &no),
                (None, Some(text)) => (text, &yes),
                _ => continue,
            };
            if !text.starts_with('\u{1}') && !name.contains(['[', '.']) && after(other, name).is_none_or(|value| value == "0") {
                texts.insert(name.to_owned(), if text.is_empty() { text } else { expr::chosen(test) });
            }
        }
        for key in yes.keys().chain(no.keys()).collect::<BTreeSet<_>>() {
            if texts.contains_key(key.strip_prefix("string:").unwrap_or(key)) {
                continue;
            }
            let before = self.get(key);
            let positive = yes.get(key).map_or(before, Option::as_ref);
            let negative = no.get(key).map_or(before, Option::as_ref);
            match (positive, negative) {
                (Some(a), Some(b)) if a == b => self.insert(key.clone(), a.clone()),
                (None, None) if key.starts_with(SURFACE) => {
                    self.remove(key);
                }
                (a, b) if key.starts_with(SURFACE) => self.insert(key.clone(), shared.keep(surfaces(test, a, b))?),
                (Some(a), _) | (None, Some(a)) if key.starts_with(cells::OPEN) => self.insert(key.clone(), a.clone()),
                (Some(a), Some(b)) if worded(key, a, b) => self.insert(key.clone(), expr::chosen(test)),
                (Some(_), Some(_)) if key.starts_with("array:") || key.starts_with("string:") => {
                    return Err("conditional text or array declaration".into());
                }
                (Some(a), Some(b)) => self.insert(key.clone(), shared.keep(format!("if({test},{a},{b})"))?),
                // GDL reads a number nothing has set as 0.
                (Some(a), None) if plain(key, a) => self.insert(key.clone(), shared.keep(format!("if({test},{a},0)"))?),
                (None, Some(b)) if plain(key, b) => self.insert(key.clone(), shared.keep(format!("if({test},0,{b})"))?),
                // Text and lists set in only one arm are not safe to read.
                _ => {
                    self.remove(key);
                    self.known.insert(key.split_once(':').map_or(key.as_str(), |(_, name)| name).to_owned());
                }
            }
        }
        for (list, length) in lengths {
            self.insert(list, length);
        }
        for (name, text) in texts {
            self.remove(&name);
            self.insert(format!("string:{name}"), text);
        }
        Ok(())
    }
}

impl Context<'_> {
    pub(super) fn program(&mut self, b: &mut Builder, scope: &mut Scope<'_>, section: &str, program: &Program) -> Result<()> {
        let lines = program.lines.clone();
        scope.shared = (std::mem::replace(&mut scope.labels, program.labels.clone()), std::mem::replace(&mut scope.lines, lines.clone()));
        scope.counted |= program.counted;
        if scope.role == "3DSC" && !b.vars.contains_key(super::WIRE) {
            b.vars.insert(super::WIRE.into(), "0".into());
        }
        let mut n = 1;
        scope.outer.clone_from(&b.guard);
        scope.called.clone_from(&b.guard);
        let result = self.block(b, scope, &lines, 0, &mut n);
        if scope.open.is_some() {
            // Even a failed group must leak no solids.
            scope.shut(b).ok();
        }
        b.guard.clone_from(&scope.outer);
        let exits = std::mem::take(&mut scope.exits);
        let mut results = std::mem::take(&mut scope.results);
        let exit = result.map_err(|e| format!("{section}:{n} {e}"))?;
        for (test, before) in exits.into_iter().rev() {
            b.vars.rejoin(&b.shared, &relative(&scope.outer, &test), &before);
        }
        if !results.is_empty() {
            // The last way out is what the others leave, unless the script
            // ran past its end, where it returns nothing.
            let last = if exit.next == Next::End { results.pop().map(|(_, values)| values) } else { None };
            scope.returned = last.unwrap_or_default();
            for (test, values) in results.into_iter().rev() {
                scope.returned = join_results(&b.shared, &relative(&scope.outer, &test), values, std::mem::take(&mut scope.returned))
                    .inspect_err(|_| b.choose(&test))
                    .map_err(|e| format!("{section}:{n} {e}"))?;
            }
        }
        if exit.next == Next::Return || exit.back.is_some() {
            return Err(format!("{section}:{n} RETURN without GOSUB"));
        }
        Ok(())
    }

    /// Whether a condition only asks for the settings dialog, which shows a part in full, before it reads how much of the
    /// part the view options show. Nobody has chosen any, so the part is what the dialog shows.
    fn previews(&self, b: &mut Builder, condition: &str, otherwise: &Lines) -> Result<bool> {
        const MODE: &str = "glob_preview_mode";
        let asks = |code: &str| code.to_ascii_lowercase().contains("libraryglobal");
        if self.dialog || !condition.to_ascii_lowercase().contains(MODE) || !otherwise.iter().any(|(_, code)| asks(code)) {
            return Ok(false);
        }
        b.vars.insert(MODE.into(), "1".into());
        let shown = expr(b, condition);
        b.vars.insert(MODE.into(), "0".into());
        Ok(number(&shown?).is_ok_and(|x| x != 0.))
    }

    pub(super) fn block(&mut self, b: &mut Builder, scope: &mut Scope<'_>, lines: &Lines, depth: u8, n: &mut usize) -> Result<Exit> {
        if depth > 40 || self.deep > 200 {
            return Err("control nesting limit".into());
        }
        self.deep += 1;
        let exit = self.steps(b, scope, lines, depth, n);
        self.deep -= 1;
        exit
    }

    fn steps(&mut self, b: &mut Builder, scope: &mut Scope<'_>, mut lines: &Lines, depth: u8, n: &mut usize) -> Result<Exit> {
        let (mut dead, mut back) = (None, None);
        while let Some(((line, code), rest)) = lines.split_first() {
            b.step()?;
            *n = *line;
            b.vars.insert("nsp".into(), scope.buffer.count(&b.shared)?);
            if scope.counted {
                let mut paths = scope.paths.iter().rev().map(|(test, stack)| (test, stack.len() - 1));
                let mut count = paths.next().map_or(scope.offsets.len() - 1, |(_, count)| count).to_string();
                for (test, own) in paths {
                    if own.to_string() != count {
                        count = b.shared.keep(format!("if({test},{own},{count})"))?;
                    }
                }
                b.vars.insert("ntr".into(), count);
            }
            lines = rest;
            if code.starts_with('\0') {
                continue;
            }
            let name = op(code);
            // Jumps out of the blocks nested here, to a label further down this one, go past what lies between.
            if let Some((passed, at)) = passed(*line, code, rest) {
                match self.called(b, scope, &passed, depth, n)? {
                    Some(ended) => dead = either(&b.shared, dead, ended)?,
                    None => return Ok(Exit { next: Next::End, dead, back }),
                }
                lines = &rest[at + 1..];
                continue;
            }
            match name.as_str() {
                "return" if code.trim().len() == 6 => {
                    // Only inputs that go their own way need their state kept.
                    if b.guard != scope.called || !scope.returns.is_empty() {
                        if scope.returns.len() >= 16 {
                            return Err("conditional return limit".into());
                        }
                        let state = scope.state(b);
                        scope.returns.push((b.guard.clone().unwrap_or_else(|| "1".into()), state));
                    }
                    return Ok(Exit { next: Next::Return, dead, back });
                }
                "gosub" | "goto" => {
                    let raw = code[name.len()..].trim();
                    let target = match label(raw) {
                        // Without quotes it is a name that holds one, unless the script has a label written so.
                        Ok(name) if raw.starts_with(['"', '\'', '\u{60}']) || !raw.contains(char::is_alphabetic) => name,
                        Ok(name) if scope.labels.contains_key(&name) || scope.shared.0.contains_key(&name) => name,
                        _ => {
                            let value = expr::rhs(b, raw)?;
                            let known = label(&value).inspect_err(|_| b.need(&value)).ok();
                            known.filter(|text| expr::settled(b, text)).ok_or("dynamic script label")?
                        }
                    };
                    // Further down the same block there is nothing to come back from.
                    if name == "goto"
                        && let Some(i) = rest.iter().position(|(_, code)| code.strip_prefix('\0') == Some(target.as_str()))
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    if !scope.labels.contains_key(&target) && scope.shared.0.contains_key(&target) {
                        let turn = |scope: &mut Scope<'_>| {
                            std::mem::swap(&mut scope.labels, &mut scope.shared.0);
                            std::mem::swap(&mut scope.lines, &mut scope.shared.1);
                        };
                        turn(scope);
                        let exit = self.block(b, scope, &[(*line, code.clone())], depth + 1, n);
                        turn(scope);
                        let exit = exit?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        continue;
                    }
                    let pos = *scope.labels.get(&target).ok_or("missing script label")?;
                    let source = scope.lines.clone();
                    // An explicit jump to an end-of-section label has no
                    // following statements and ends that section.
                    if pos == source.len() {
                        scope.leave(b)?;
                        return Ok(Exit { next: Next::End, dead, back });
                    }
                    if name == "goto" {
                        // Nothing after the jump runs, even when its target
                        // reached the end of the section on its own.
                        let mut exit = self.block(b, scope, &source[pos..], depth + 1, n)?;
                        if exit.next == Next::Run {
                            scope.leave(b)?;
                            exit.next = Next::End;
                        }
                        return Ok(Exit {
                            next: exit.next,
                            dead: either(&b.shared, dead, exit.dead)?,
                            back: either(&b.shared, back, exit.back)?,
                        });
                    }
                    match self.called(b, scope, &source[pos..], depth, n)? {
                        Some(ended) => dead = either(&b.shared, dead, ended)?,
                        None => return Ok(Exit { next: Next::End, dead, back }),
                    }
                }
                "end" | "exit" => {
                    let mut returned = Vec::new();
                    for arg in arguments(code[name.len()..].trim())? {
                        if arg.split_once('(').is_some_and(|(op, _)| matches!(op.trim().to_ascii_lowercase().as_str(), "get" | "use")) {
                            returned.extend(operands(b, arg, &mut scope.buffer)?.into_iter().map(Binding::Number));
                        } else {
                            returned.push(Binding::read(b, arg)?);
                        }
                        if returned.len() > 4096 {
                            return Err("macro return limit".into());
                        }
                    }
                    scope.results.push((b.guard.clone().unwrap_or_else(|| "1".into()), returned));
                    scope.leave(b)?;
                    return Ok(Exit { next: Next::End, dead, back });
                }
                "if" => {
                    let (i, alt) = end(rest, "if")?;
                    let mut yes = &rest[..alt.unwrap_or(i)];
                    let mut no = alt.map_or(&rest[..0], |a| &rest[a + 1..i]);
                    let mut after = &rest[i + 1..];
                    // An arm that ends by jumping further down this block goes past what the other still does.
                    let mut arms: [Vec<(usize, String)>; 2];
                    let jumps = |arm: &Lines, after: &Lines| arm.last().and_then(|(_, code)| forward(after, code));
                    if jumps(yes, after).or_else(|| jumps(no, after)).is_some() {
                        arms = [yes.to_vec(), no.to_vec()];
                        for _ in 0..16 {
                            // The nearest label first.
                            let next = (0..2).filter_map(|k| Some((jumps(&arms[k], after)?, k))).min();
                            let Some((at, k)) = next else { break };
                            arms[k].pop();
                            let away =
                                arms[1 - k].last().is_some_and(|(_, code)| matches!(op(code).as_str(), "goto" | "return" | "end" | "exit"));
                            if !away {
                                arms[1 - k].extend_from_slice(&after[..at]);
                            }
                            after = &after[at + 1..];
                        }
                        (yes, no) = (&arms[0], &arms[1]);
                    }
                    let condition = code[2..].trim();
                    if !condition.to_ascii_lowercase().ends_with("then") {
                        return Err("expected THEN".into());
                    }
                    let test = match expr(b, &condition[..condition.len() - 4]) {
                        Err(why) if why.starts_with("undeclared dictionary") => {
                            self.warn("tests of a dictionary nobody has passed read as false");
                            "0".into()
                        }
                        test => b.shared.answered(test?),
                    };
                    // What the arms around this one say already.
                    let known = if number(&test).is_err() { cases::settled(&b.shared, &b.guard, &test) } else { None };
                    let mut test = known.map_or(test, |x| u8::from(x != 0.).to_string());
                    if number(&test) == Ok(0.) && self.previews(b, &condition[..condition.len() - 4], no)? {
                        test = "1".into();
                    }
                    b.shared.tests.borrow_mut().insert(positive(&test).0.to_owned());
                    let exit = if let Ok(value) = number(&test) {
                        self.block(b, scope, if value == 0. { no } else { yes }, depth + 1, n)?
                    } else {
                        self.branch(b, scope, &test, [yes, no], depth + 1, n)?
                    };
                    (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                    if exit.next != Next::Run {
                        return Ok(Exit { next: exit.next, dead, back });
                    }
                    lines = after;
                }
                "for" => {
                    let (i, _) = end(rest, "for")?;
                    let header = code[3..].trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
                    let (var, bounds) = header.split_once('=').ok_or("FOR assignment")?;
                    let var = key(b, var)?;
                    if rest[i].1[4..].trim().to_lowercase() != var {
                        return Err("NEXT variable mismatch".into());
                    }
                    let (start, stop) = bounds.split_once(" to ").ok_or("FOR range")?;
                    let (stop, step) = stop.split_once(" step ").unwrap_or((stop, "1"));
                    let num = |b: &Builder, s: &str| b.fixed::<f64>(&expr(b, s)?, "dynamic loop bound").and_then(finite);
                    let step = num(b, step)?;
                    let (first, last) = (expr(b, start)?, expr(b, stop)?);
                    // Bounds the inputs choose from a few: each pass it may come to is one of its own.
                    if (number(&first).is_err() || number(&last).is_err())
                        && step.abs() == 1.
                        && let (Some(starts), Some(ends)) = (cells::whole(b, &first), cells::whole(b, &last))
                        && let (Some(low), Some(high)) = (starts.first().min(ends.first()), starts.last().max(ends.last()))
                        && high - low <= 64
                    {
                        let mut passes: Vec<i64> = (*low..=*high).collect();
                        if step < 0. {
                            passes.reverse();
                        }
                        let (from, to) = ((first.as_str(), &starts), (last.as_str(), &ends));
                        let reach = if step > 0. { [from, to] } else { [to, from] };
                        for k in passes {
                            b.step()?;
                            let test = expr::within(b, k, reach)?;
                            let k = k.to_string();
                            b.vars.insert(var.clone(), k.clone());
                            let exit = match number(&test) {
                                Ok(0.) => continue,
                                Ok(_) => self.block(b, scope, &rest[..i], depth + 1, n)?,
                                Err(_) => {
                                    b.shared.tests.borrow_mut().insert(positive(&test).0.to_owned());
                                    self.branch(b, scope, &test, [&rest[..i], &[]], depth + 1, n)?
                                }
                            };
                            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                            if exit.next != Next::Run {
                                return Ok(Exit { next: exit.next, dead, back });
                            }
                            if b.vars.get(&var) != Some(&k) {
                                return Err("dynamic loop counter".into());
                            }
                        }
                        let after = expr::extreme(
                            b,
                            if step > 0. { "max" } else { "min" },
                            &[expr::combine(&last, "+", &step.to_string())?, first],
                        )?;
                        b.vars.insert(var, after);
                        lines = &rest[i + 1..];
                        continue;
                    }
                    // As many as the inputs say, from one of a few on: those few, and then an array.
                    if step == 1.
                        && number(&last).is_err()
                        && let Some(starts) = cells::whole(b, &first)
                        && let (Some(low), Some(high)) = (starts.first(), starts.last())
                        && high - low <= 16
                        && self.repeated(b, scope, &rest[..i], (&var, (&first, &starts), &last), (depth + 1, n))?
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    let (mut current, stop) = (num(b, start)?, num(b, stop)?);
                    if step == 0. {
                        return Err("zero loop step".into());
                    }
                    while if step > 0. { current <= stop } else { current >= stop } {
                        b.step()?;
                        b.vars.insert(var.clone(), current.to_string());
                        let exit = self.block(b, scope, &rest[..i], depth + 1, n)?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        current = b.fixed::<f64>(b.vars.get(&var).ok_or("dynamic loop counter")?, "dynamic loop counter")? + step;
                    }
                    b.vars.insert(var, current.to_string());
                    lines = &rest[i + 1..];
                }
                "paragraph" => {
                    let ends = rest.iter().position(|(_, code)| op(code) == "endparagraph").ok_or("unterminated paragraph")?;
                    lines = &rest[ends + 1..];
                }
                // A jump into one arm of a condition goes on past the other.
                "else" => lines = &rest[end(rest, "if")?.0 + 1..],
                "endif" => {}
                "while" | "do" | "repeat" => {
                    let (i, _) = end(rest, &name)?;
                    let until = rest[i].1.trim();
                    let test = match name.as_str() {
                        "while" => &code[5..code.len() - 2],
                        _ => &until[5..],
                    };
                    let holds = |b: &Builder| b.fixed::<f64>(&expr(b, test)?, "dynamic loop condition").map(|x| x != 0.);
                    while name != "while" || holds(b)? {
                        b.step()?;
                        let exit = self.block(b, scope, &rest[..i], depth + 1, n)?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        if name != "while" && holds(b)? == (name == "repeat") {
                            break;
                        }
                    }
                    lines = &rest[i + 1..];
                }
                "group" => {
                    let key = group_name(b, &code[name.len()..])?;
                    // Arms that exclude each other may each define a group of one name.
                    let same = |form: &Value| form["visible"].as_str() == b.guard.as_deref();
                    if scope.open.is_some()
                        || scope.groups.len() >= 1024
                        || scope.groups.get(&key).is_some_and(|forms| forms.iter().any(same))
                    {
                        return Err("nested or repeated group".into());
                    }
                    // GROUP has its own basis but shares the attribute and variable state.
                    scope.open = Some(Open {
                        name: key,
                        offsets: std::mem::replace(&mut scope.offsets, vec![Frame::default()]),
                        paths: std::mem::take(&mut scope.paths),
                        cuts: std::mem::take(&mut b.cuts),
                        inherited: std::mem::take(&mut scope.inherited_cuts),
                        forms: std::mem::replace(&mut b.data["forms"], json!([])),
                    });
                }
                "endgroup" => {
                    let name = scope.open.as_ref().ok_or("no group to end")?.name.clone();
                    let mut shapes = scope.shut(b)?;
                    scope.groups.entry(name).or_default().append(shapes.as_array_mut().ok_or("missing group bodies")?);
                }
                "killgroup" => scope.kill_group(b, &code[name.len()..])?,
                "placegroup" => self.each_path(b, scope, |_, b, scope| scope.place_group(b, code[name.len()..].trim()))?,
                "dict" => {
                    for var in arguments(code[4..].trim())? {
                        let name = key(b, var)?;
                        // Repeating DICT resets the previous dictionary, for
                        // example a fresh result record inside a loop.
                        if name.contains(['.', '[']) {
                            return Err("invalid dictionary declaration".into());
                        }
                        b.vars.insert(format!("dict:{name}"), String::new());
                        Binding::Dictionary(Vec::new()).set(&mut b.vars, name)?;
                    }
                }
                "dim" => {
                    for var in arguments(code[3..].trim())? {
                        let (name, dims) = var.split_once('[').ok_or("invalid array declaration")?;
                        let k = key(b, name)?;
                        let dims = dims.strip_suffix(']').ok_or("invalid array declaration")?;
                        let mut sizes = Vec::new();
                        for item in dims.split(']') {
                            let dim =
                                if sizes.is_empty() { item } else { item.trim().strip_prefix('[').ok_or("invalid dimension")? }.trim();
                            let len = if dim.is_empty() {
                                0
                            } else {
                                let count = b.fixed::<usize>(&expr(b, dim)?, "unsupported array dimensions")?;
                                Some(count).filter(|n| (1..=65536).contains(n)).ok_or("unsupported array dimensions")?
                            };
                            sizes.push(len.to_string());
                            if sizes.len() > 2 {
                                return Err("unsupported array dimensions".into());
                            }
                        }
                        b.vars.insert(format!("array:{k}"), sizes.join(","));
                    }
                }
                "cutend" => {
                    if b.cuts.len() > scope.inherited_cuts
                        && let Some(cut) = b.cuts.pop()
                    {
                        cut.close(b)?;
                    } else {
                        self.warn("CUTEND with no cut to end");
                    }
                }
                "cutplane" | "cutplane{2}" | "cutplane{3}" | "cutpoly" | "cutpolya" | "cutform" | "cutform{2}" | "cutshape" => {
                    if b.cuts.len() >= 256 {
                        return Err("cutting plane limit".into());
                    }
                    let mut voids = Vec::new();
                    self.each_way(b, scope, code, |context, b, scope| {
                        voids.extend(context.cutter(b, scope, &name, code[name.len()..].trim())?);
                        Ok(())
                    })?;
                    let cut = Cut::new(b, voids)?;
                    b.cuts.push(cut);
                }
                _ => self.each_way(b, scope, code, |context, b, scope| context.statement(b, scope, code))?,
            }
        }
        Ok(Exit { next: Next::Run, dead, back })
    }

    /// Run lines that end in RETURN, and tell which inputs ended the script inside. Nothing when all of them did.
    fn called(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        lines: &Lines,
        depth: u8,
        n: &mut usize,
    ) -> Result<Option<Option<String>>> {
        let entered = b.guard.clone();
        let called = std::mem::replace(&mut scope.called, entered.clone());
        let outer = std::mem::take(&mut scope.returns);
        let exit = self.block(b, scope, lines, depth + 1, n);
        let mut returns = std::mem::replace(&mut scope.returns, outer);
        scope.called = called;
        let exit = exit?;
        let ended = match exit.next {
            Next::Run | Next::End => {
                // The script ends where nothing says to go back.
                if exit.next == Next::Run {
                    scope.leave(b)?;
                }
                let Some(back) = exit.back.as_deref() else { return Ok(None) };
                Some(negated(back))
            }
            Next::Return => exit.dead,
        };
        b.guard = match &ended {
            Some(test) => guard(&b.shared, &entered, &negated(test))?,
            None => entered.clone(),
        };
        if let Some((_, last)) = returns.pop() {
            (scope.offsets, scope.paths) = last.stacks;
            b.cuts = last.cuts;
            scope.buffer = last.buffer;
            scope.faces = last.faces;
            b.surface = last.surface;
            b.vars.replace(last.vars);
            for (test, early) in returns.into_iter().rev() {
                let test = relative(&entered, &test);
                scope.rejoin(b, &test, early).inspect_err(|_| b.choose(&test))?;
            }
        }
        Ok(Some(ended))
    }

    /// Run a statement in each set of coordinates an input chooses between.
    /// It reads the same variables and parameter buffer every time.
    pub(super) fn each_path<'a>(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'a>,
        mut run: impl FnMut(&mut Self, &mut Builder, &mut Scope<'a>) -> Result<()>,
    ) -> Result<()> {
        if scope.paths.is_empty() {
            run(self, b, scope)?;
            return scope.offsets.last_mut().map_or(Ok(()), |frame| frame.share(&b.shared));
        }
        let (parent, vars, buffer) = (b.guard.clone(), b.vars.values.clone(), scope.buffer.clone());
        let faces = scope.faces.clone();
        let mut left: Option<Faces> = None;
        let mut after = Vec::new();
        for (test, stack) in std::mem::take(&mut scope.paths) {
            b.vars.values.clone_from(&vars);
            scope.buffer.clone_from(&buffer);
            scope.faces.clone_from(&faces);
            scope.offsets = stack;
            b.guard = guard(&b.shared, &parent, &test)?;
            run(self, b, scope)?;
            if left.as_ref().is_some_and(|left| *left != scope.faces) {
                b.choose(&test);
                return Err("conditional face".into());
            }
            left = Some(scope.faces.clone());
            after.push((test, std::mem::take(&mut scope.offsets)));
        }
        b.guard = parent;
        (scope.offsets, scope.paths) = collapse(&b.shared, after)?;
        Ok(())
    }

    /// Run both arms from the same state under their own tests, then join
    /// what they left. An arm that ends the script leaves the rest of it to
    /// the inputs of the other, wherever the condition is nested.
    pub(super) fn branch(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        test: &str,
        [yes, no]: [&Lines; 2],
        depth: u8,
        n: &mut usize,
    ) -> Result<Exit> {
        let parent = b.guard.clone();
        let stacks = (scope.offsets.clone(), scope.paths.clone());
        let (queue, surface) = ((scope.buffer.clone(), scope.faces.clone()), b.surface.clone());
        let (cuts, opened) = (b.cuts.clone(), b.opened);
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, test: &str, lines: &Lines| {
            b.vars.open_branch();
            b.guard = guard(&b.shared, &parent, test)?;
            let group = scope.open.as_ref().map(|open| open.name.clone());
            let exit = context.block(b, scope, lines, depth, n)?;
            if group.as_ref() != scope.open.as_ref().map(|open| &open.name) {
                b.choose(test);
                return Err("conditional group".into());
            }
            b.guard.clone_from(&parent);
            let left = std::mem::replace(&mut scope.offsets, stacks.0.clone());
            let paths = std::mem::replace(&mut scope.paths, stacks.1.clone());
            let buffer = (std::mem::replace(&mut scope.buffer, queue.0.clone()), std::mem::replace(&mut scope.faces, queue.1.clone()));
            let own = std::mem::replace(&mut b.surface, surface.clone());
            let open = std::mem::replace(&mut b.cuts, cuts.clone());
            Ok((exit, (left, paths), buffer, (own, open), b.vars.finish_branch()?))
        };
        // What stops one arm may be what the other never does.
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, own: &str, lines: &Lines| {
            arm(context, b, scope, own, lines).inspect_err(|_: &String| b.need(test))
        };
        let (on, stack, buffer, (surface, cuts), changes) = arm(self, b, scope, test, yes)?;
        let (off, other, other_buffer, (other_surface, other_cuts), other_changes) = arm(self, b, scope, &negated(test), no)?;
        let ([dead, back], [dead_off, back_off]) = (on.under(&b.shared, test)?, off.under(&b.shared, &negated(test))?);
        let (dead, back) = (either(&b.shared, dead, dead_off)?, either(&b.shared, back, back_off)?);
        if on.next != Next::Run && off.next != Next::Run {
            // Whatever did not return has ended, and the other way round.
            return Ok(match back {
                Some(_) => Exit { next: Next::Return, dead, back: None },
                None => Exit { next: Next::End, dead: None, back: None },
            });
        }
        if on.next != Next::Run || off.next != Next::Run {
            let (stack, buffer, surface, cuts, changes) = if on.next != Next::Run {
                (other, other_buffer, other_surface, other_cuts, other_changes)
            } else {
                (stack, buffer, surface, cuts, changes)
            };
            (scope.offsets, scope.paths) = stack;
            b.cuts = cuts;
            (scope.buffer, scope.faces) = buffer;
            b.surface = surface;
            b.vars.apply(changes);
        } else {
            if buffer.1 != other_buffer.1 {
                b.choose(test);
                return Err("conditional state change".into());
            }
            (scope.offsets, scope.paths) = join_stacks(&b.shared, test, stack, other).inspect_err(|_| b.choose(test))?;
            b.surface = b.shared.tint(test, surface, other_surface);
            b.cuts = cut::join(b, opened, cuts, other_cuts).ok_or("conditional cutting plane").inspect_err(|_| b.choose(test))?;
            scope.faces = buffer.1;
            scope.buffer = Buffer::join(&b.shared, test, buffer.0, other_buffer.0).inspect_err(|_| b.choose(test))?;
            b.vars.join_branches(&b.shared, test, changes, other_changes).inspect_err(|_| b.choose(test))?;
        }
        if let Some(gone) = either(&b.shared, dead.clone(), back.clone())? {
            b.guard = guard(&b.shared, &parent, &negated(&gone))?;
        }
        Ok(Exit { next: Next::Run, dead, back })
    }
}
