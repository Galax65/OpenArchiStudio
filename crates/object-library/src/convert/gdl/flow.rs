//! Bounded control flow. Static labels belong to one script section.
use super::*;
use expr::{expr, key};

type Lines = [(usize, String)];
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
struct Exit {
    next: Next,
    dead: Option<String>,
    back: Option<String>,
}

impl Exit {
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

/// What a script has when some inputs leave it early.
struct State {
    vars: BTreeMap<String, String>,
    stacks: (Stack, Paths),
    buffer: Buffer,
    surface: String,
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
    let mut code = String::new();
    let mut first = 0;
    for (i, line) in source.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
        if line.len() > 4096 || line.contains('\0') || result.len() > 32768 {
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
            if code.len() > 32768 {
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
                        continue;
                    }
                }
            }
            result.push((first, std::mem::take(&mut code)));
        }
    }
    if !code.is_empty() {
        return Err("incomplete statement".into());
    }
    Ok(result)
}

fn inline_statement(code: &str) -> Result<String> {
    if code.is_empty() {
        return Err("empty inline branch".into());
    }
    Ok(if label(code).is_ok() { format!("goto {code}") } else { code.to_owned() })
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
                && lower[..i].ends_with(|c: char| c.is_whitespace() || c == ')')
                && (i + keyword.len() == lower.len() || lower[i + keyword.len()..].starts_with(char::is_whitespace))
            {
                return Some(i);
            }
        }
    }
    None
}

fn op(code: &str) -> String {
    code.split([' ', '\t', '(']).next().unwrap_or_default().to_ascii_lowercase()
}

fn end(lines: &Lines, block: &str) -> Result<(usize, Option<usize>)> {
    let mut stack = vec![block.to_string()];
    let mut alt = None;
    for (i, (_, s)) in lines.iter().enumerate() {
        match op(s).as_str() {
            "if" | "for" | "group" => stack.push(op(s)),
            "else" if stack.len() == 1 && (block != "if" || alt.replace(i).is_some()) => {
                return Err("unexpected else".into());
            }
            close @ ("endif" | "next" | "endgroup") => {
                let expected = if close == "next" { "for" } else { &close[3..] };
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

fn guard(shared: &Shared, parent: &Option<String>, cond: &str) -> Result<Option<String>> {
    let test = match parent {
        Some(p) => format!("and({p},{cond})"),
        None => cond.into(),
    };
    shared.keep(test).map(Some)
}

fn negated(test: &str) -> String {
    format!("not({test})")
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
    groups: BTreeMap<String, Vec<Value>>,
    grouping: bool,
    /// Under what test the master script ended early, and its variables then.
    exits: Vec<(String, BTreeMap<String, String>)>,
    outer: Option<String>,
    /// What each way out of this section returns.
    results: Vec<(String, Vec<Binding>)>,
    /// The guard the running subroutine was entered under, and what the
    /// inputs that left it early had.
    called: Option<String>,
    returns: Vec<(String, State)>,
    labels: BTreeMap<String, usize>,
    lines: std::sync::Arc<Lines>,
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
            groups: BTreeMap::new(),
            grouping: false,
            exits: Vec::new(),
            outer: None,
            results: Vec::new(),
            called: None,
            returns: Vec::new(),
            labels: BTreeMap::new(),
            lines: Default::default(),
        }
    }
}

fn group_name(b: &Builder, raw: &str) -> Result<String> {
    let name = string(&expr::rhs(b, raw.trim())?)?;
    if name.is_empty() || name.len() > 256 {
        return Err("invalid group name".into());
    }
    Ok(name)
}

impl Scope<'_> {
    /// Each view's script runs after the master, whichever way it ended.
    fn leave(&mut self, b: &Builder) -> Result<()> {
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

    fn state(&self, b: &Builder) -> State {
        State {
            vars: b.vars.values.clone(),
            stacks: (self.offsets.clone(), self.paths.clone()),
            buffer: self.buffer.clone(),
            surface: b.surface.clone(),
        }
    }

    /// Go on with what `early` left where `test` holds.
    fn rejoin(&mut self, b: &mut Builder, test: &str, early: State) -> Result<()> {
        if b.surface != early.surface {
            return Err("conditional state change".into());
        }
        let now = (std::mem::take(&mut self.offsets), std::mem::take(&mut self.paths));
        (self.offsets, self.paths) = join_stacks(&b.shared, test, early.stacks, now)?;
        self.buffer = join_buffers(&b.shared, test, early.buffer, std::mem::take(&mut self.buffer))?;
        b.vars.rejoin(&b.shared, test, &early.vars);
        Ok(())
    }

    fn place_group(&self, b: &mut Builder, source: &str) -> Result<()> {
        let find = |name| -> Result<&Vec<Value>> { self.groups.get(&group_name(b, name)?).ok_or_else(|| "unknown group".into()) };
        let (solids, holes) = if let Some((op, rest)) = source.split_once('(')
            && op.trim().eq_ignore_ascii_case("subgroup")
        {
            let args = arguments(rest.strip_suffix(')').ok_or("missing closing parenthesis")?)?;
            let [a, b] = args.as_slice() else { return Err("unsupported group difference".into()) };
            (find(a)?, find(b)?.as_slice())
        } else {
            (find(source)?, &[][..])
        };
        if solids.is_empty() {
            return Ok(());
        }
        let count = b.data["forms"].as_array().ok_or("missing forms")?.len();
        // A native void also affects earlier solids. Never cut an unrelated
        // part of the object when a local difference cannot be isolated.
        if !holes.is_empty() && count != 0 {
            return Err("group difference needs isolated solids".into());
        }
        let frame = self.offsets.last().ok_or("coordinate stack")?;
        let outer = b.guard.clone();
        let result = (|| {
            for (i, form) in solids.iter().chain(holes).enumerate() {
                b.step()?;
                let mut placed = frame.place(form)?;
                if i >= solids.len() {
                    placed["void"] = json!(true);
                    placed["cuts"] = json!("forms");
                    placed["material"] = json!("");
                }
                b.guard = match placed["visible"].as_str() {
                    Some(test) => guard(&b.shared, &outer, test)?,
                    None => outer.clone(),
                };
                b.push("forms", placed)?;
            }
            Ok(())
        })();
        b.guard = outer;
        if result.is_err() {
            b.data["forms"].as_array_mut().ok_or("missing forms")?.truncate(count);
        }
        result
    }
}

type Buffer = std::collections::VecDeque<String>;

fn join_buffers(shared: &Shared, test: &str, yes: Buffer, no: Buffer) -> Result<Buffer> {
    if yes.len() != no.len() {
        return Err("conditional state change".into());
    }
    let either = |(a, b)| if a == b { Ok(a) } else { shared.keep(format!("if({test},{a},{b})")) };
    yes.into_iter().zip(no).map(either).collect()
}

/// What a macro returns, whichever way out its inputs take.
fn join_results(shared: &Shared, test: &str, yes: Vec<Binding>, no: Vec<Binding>) -> Result<Vec<Binding>> {
    let number = |a: String, b: String| if a == b { Ok(a) } else { shared.keep(format!("if({test},{a},{b})")) };
    let count = yes.len().max(no.len());
    let padded = |v: Vec<Binding>| v.into_iter().chain(std::iter::repeat_with(|| Binding::Number("0".into()))).take(count);
    padded(yes)
        .zip(padded(no))
        .map(|pair| match pair {
            (a, b) if a == b => Ok(a),
            (Binding::Number(a), Binding::Number(b)) => number(a, b).map(Binding::Number),
            (Binding::Array(size, a), Binding::Array(other, b))
                if size == other
                    && a.len() == b.len()
                    && a.iter().zip(&b).all(|(x, y)| (x.0, &x.1) == (y.0, &y.1) && (!x.0 || x.2 == y.2)) =>
            {
                let cells = a.into_iter().zip(b).map(|((text, at, x), (_, _, y))| Ok((text, at, number(x, y)?)));
                Ok(Binding::Array(size, cells.collect::<Result<_>>()?))
            }
            _ => Err("conditional macro return".into()),
        })
        .collect()
}

/// Every name a script may set, and some it only compares.
pub(super) fn written(source: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut listing = false;
    for line in source.lines() {
        let line = line.to_lowercase();
        listing |= ["returned_parameters", "request", "application_query", "libraryglobal", "dim", "split", "input", "parameters"]
            .iter()
            .any(|word| line.contains(word));
        if listing {
            names.extend(words(&line).map(str::to_owned));
            listing = line.split('!').next().is_some_and(|code| code.trim_end().ends_with(','));
        } else {
            for (at, _) in line.match_indices(['=', '[']) {
                names.extend(words(&line[..at]).last().map(str::to_owned));
            }
        }
    }
    names
}

type Changes = BTreeMap<String, Option<String>>;

impl Variables {
    /// Restore the incoming state in place and keep only the writes from
    /// this arm. The enclosing arm sees the eventual joined result once.
    fn finish_branch(&mut self) -> Result<Changes> {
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
        for key in early.keys().chain(self.values.keys()).cloned().collect::<BTreeSet<_>>() {
            let joined = match (early.get(&key), self.get(&key)) {
                (a, now) if a == now => continue,
                (Some(a), Some(now)) if !key.starts_with("array:") && !key.starts_with("string:") => {
                    shared.keep(format!("if({test},{a},{now})")).ok()
                }
                _ => None,
            };
            match joined {
                Some(value) => self.insert(key, value),
                None => {
                    self.remove(&key);
                    self.known.insert(key);
                }
            }
        }
    }

    fn join_branches(&mut self, shared: &Shared, test: &str, yes: Changes, no: Changes) -> Result<()> {
        for key in yes.keys().chain(no.keys()).collect::<BTreeSet<_>>() {
            let before = self.get(key);
            let positive = yes.get(key).map_or(before, Option::as_ref);
            let negative = no.get(key).map_or(before, Option::as_ref);
            match (positive, negative) {
                (Some(a), Some(b)) if a == b => self.insert(key.clone(), a.clone()),
                (Some(_), Some(_)) if key.starts_with("array:") || key.starts_with("string:") => {
                    return Err("conditional text or array declaration".into());
                }
                (Some(a), Some(b)) => self.insert(key.clone(), shared.keep(format!("if({test},{a},{b})"))?),
                // A variable defined in only one arm is not safe to read.
                _ => {
                    self.remove(key);
                }
            }
        }
        Ok(())
    }
}

impl Context<'_> {
    pub(super) fn program(&mut self, b: &mut Builder, scope: &mut Scope<'_>, section: &str, source: &str) -> Result<()> {
        let lines: std::sync::Arc<Lines> = lines(source)?.into();
        scope.lines = lines.clone();
        scope.labels.clear();
        for (i, (_, code)) in lines.iter().enumerate() {
            if let Some(name) = code.strip_prefix('\0')
                && scope.labels.insert(name.to_owned(), i + 1).is_some()
            {
                return Err("duplicate script label".into());
            }
        }
        let mut n = 1;
        scope.outer.clone_from(&b.guard);
        scope.called.clone_from(&b.guard);
        let result = self.block(b, scope, &lines, 0, &mut n);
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

    fn block(&mut self, b: &mut Builder, scope: &mut Scope<'_>, mut lines: &Lines, depth: u8, n: &mut usize) -> Result<Exit> {
        if depth > 16 {
            return Err("control nesting limit".into());
        }
        let (mut dead, mut back) = (None, None);
        while let Some(((line, code), rest)) = lines.split_first() {
            b.step()?;
            *n = *line;
            b.vars.insert("nsp".into(), scope.buffer.len().to_string());
            lines = rest;
            if code.starts_with('\0') {
                continue;
            }
            let name = op(code);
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
                        Ok(name) => name,
                        Err(_) => {
                            let value = expr::rhs(b, raw)?;
                            label(&value).map_err(|_| {
                                b.need(&value);
                                "dynamic script label"
                            })?
                        }
                    };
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
                        return Ok(Exit { next: exit.next, dead: either(&b.shared, dead, exit.dead)?, back: either(&b.shared, back, exit.back)? });
                    }
                    let entered = b.guard.clone();
                    let called = std::mem::replace(&mut scope.called, entered.clone());
                    let outer = std::mem::take(&mut scope.returns);
                    let exit = self.block(b, scope, &source[pos..], depth + 1, n);
                    let mut returns = std::mem::replace(&mut scope.returns, outer);
                    scope.called = called;
                    let exit = exit?;
                    let ended = match exit.next {
                        Next::Run => return Err("subroutine lacks RETURN".into()),
                        Next::End if exit.back.is_none() => return Ok(Exit { next: Next::End, dead, back }),
                        Next::End => exit.back.as_deref().map(negated),
                        Next::Return => exit.dead,
                    };
                    b.guard = match &ended {
                        Some(test) => guard(&b.shared, &entered, &negated(test))?,
                        None => entered.clone(),
                    };
                    if let Some((_, last)) = returns.pop() {
                        (scope.offsets, scope.paths) = last.stacks;
                        scope.buffer = last.buffer;
                        b.surface = last.surface;
                        b.vars.replace(last.vars);
                        for (test, early) in returns.into_iter().rev() {
                            let test = relative(&entered, &test);
                            scope.rejoin(b, &test, early).inspect_err(|_| b.choose(&test))?;
                        }
                    }
                    dead = either(&b.shared, dead, ended)?;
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
                    let yes = &rest[..alt.unwrap_or(i)];
                    let no = alt.map_or(&rest[..0], |a| &rest[a + 1..i]);
                    let condition = code[2..].trim();
                    if !condition.to_ascii_lowercase().ends_with("then") {
                        return Err("expected THEN".into());
                    }
                    let test = b.shared.answered(expr(b, &condition[..condition.len() - 4])?);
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
                    lines = &rest[i + 1..];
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
                    let num = |s: &str| b.fixed::<i32>(&expr(b, s)?, "dynamic loop bound");
                    let (mut current, stop, step) = (num(start)?, num(stop)?, num(step)?);
                    if step == 0 {
                        return Err("zero loop step".into());
                    }
                    while if step > 0 { current <= stop } else { current >= stop } {
                        b.step()?;
                        b.vars.insert(var.clone(), current.to_string());
                        let exit = self.block(b, scope, &rest[..i], depth + 1, n)?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        current = b.fixed(b.vars.get(&var).ok_or("dynamic loop counter")?, "dynamic loop counter")?;
                        current = current.checked_add(step).ok_or("loop overflow")?;
                    }
                    b.vars.insert(var, current.to_string());
                    lines = &rest[i + 1..];
                }
                "group" => {
                    let key = group_name(b, &code[name.len()..])?;
                    if scope.grouping || scope.groups.len() >= 128 || scope.groups.contains_key(&key) || !b.vars.branches.is_empty() {
                        return Err("nested, repeated or conditional group".into());
                    }
                    let (i, _) = end(rest, "group")?;
                    // GROUP has its own basis but shares the attribute and
                    // variable state. Even a failed group must leak no solids.
                    let saved = std::mem::replace(&mut scope.offsets, vec![Frame::default()]);
                    let paths = std::mem::take(&mut scope.paths);
                    scope.grouping = true;
                    let outer_cuts = std::mem::take(&mut b.cuts);
                    let inherited = std::mem::take(&mut scope.inherited_cuts);
                    let previous = b.data["forms"].take();
                    b.data["forms"] = json!([]);
                    let result = self.block(b, scope, &rest[..i], depth + 1, n);
                    let mut shapes = std::mem::replace(&mut b.data["forms"], previous);
                    let cuts = std::mem::replace(&mut b.cuts, outer_cuts);
                    scope.inherited_cuts = inherited;
                    scope.grouping = false;
                    scope.offsets = saved;
                    scope.paths = paths;
                    let exit = result?;
                    if exit.next != Next::Run || exit.dead.is_some() || exit.back.is_some() || !cuts.is_empty() {
                        return Err("unfinished group".into());
                    }
                    scope.groups.insert(key, std::mem::take(shapes.as_array_mut().ok_or("missing group bodies")?));
                    lines = &rest[i + 1..];
                }
                "killgroup" => {
                    let key = group_name(b, &code[name.len()..])?;
                    if !b.vars.branches.is_empty() {
                        return Err("conditional group removal".into());
                    }
                    scope.groups.get_mut(&key).ok_or("unknown group")?.clear();
                }
                "placegroup" => self.each_path(b, scope, |_, b, scope| scope.place_group(b, code[name.len()..].trim()))?,
                "vert" if rest.len() >= 4 && rest[..3].iter().all(|(_, cmd)| op(cmd) == "vert") && op(&rest[3].1) == "coor" => {
                    // Four texture axes followed by COOR are not mesh faces.
                    self.warn("texture coordinates require mapping");
                    lines = &rest[4..];
                }
                "dict" => {
                    for var in arguments(code[4..].trim())? {
                        let name = key(b, var)?;
                        // Repeating DICT resets the previous dictionary, for
                        // example a fresh result record inside a loop.
                        if name.contains(['.', '[']) || has_field(&b.vars, &name) && !b.vars.contains_key(&format!("dict:{name}")) {
                            return Err("invalid dictionary declaration".into());
                        }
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
                _ if name.starts_with("cut") && !scope.paths.is_empty() => {
                    if name != "cutend" {
                        return Err("cut in conditional coordinates".into());
                    }
                    self.statement(b, scope, code)?;
                }
                _ => self.each_path(b, scope, |context, b, scope| context.statement(b, scope, code))?,
            }
        }
        Ok(Exit { next: Next::Run, dead, back })
    }

    /// Run a statement in each set of coordinates an input chooses between.
    /// It reads the same variables and parameter buffer every time.
    fn each_path<'a>(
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
        let mut after = Vec::new();
        for (test, stack) in std::mem::take(&mut scope.paths) {
            b.vars.values.clone_from(&vars);
            scope.buffer.clone_from(&buffer);
            scope.offsets = stack;
            b.guard = guard(&b.shared, &parent, &test)?;
            run(self, b, scope)?;
            after.push((test, std::mem::take(&mut scope.offsets)));
        }
        b.guard = parent;
        (scope.offsets, scope.paths) = collapse(&b.shared, after)?;
        Ok(())
    }

    /// Run both arms from the same state under their own tests, then join
    /// what they left. An arm that ends the script leaves the rest of it to
    /// the inputs of the other, wherever the condition is nested.
    fn branch(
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
        let (queue, surface) = (scope.buffer.clone(), b.surface.clone());
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, test: &str, lines: &Lines| {
            b.vars.branches.push(Changes::new());
            b.guard = guard(&b.shared, &parent, test)?;
            let exit = context.block(b, scope, lines, depth, n)?;
            b.guard.clone_from(&parent);
            let left = std::mem::replace(&mut scope.offsets, stacks.0.clone());
            let paths = std::mem::replace(&mut scope.paths, stacks.1.clone());
            let buffer = std::mem::replace(&mut scope.buffer, queue.clone());
            let own = std::mem::replace(&mut b.surface, surface.clone());
            Ok((exit, (left, paths), buffer, own, b.vars.finish_branch()?))
        };
        // What stops one arm may be what the other never does.
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, own: &str, lines: &Lines| {
            arm(context, b, scope, own, lines).inspect_err(|_: &String| b.need(test))
        };
        let (on, stack, buffer, surface, changes) = arm(self, b, scope, test, yes)?;
        let (off, other, other_buffer, other_surface, other_changes) = arm(self, b, scope, &negated(test), no)?;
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
            let (stack, buffer, surface, changes) =
                if on.next != Next::Run { (other, other_buffer, other_surface, other_changes) } else { (stack, buffer, surface, changes) };
            (scope.offsets, scope.paths) = stack;
            scope.buffer = buffer;
            b.surface = surface;
            for (key, value) in changes {
                match value {
                    Some(value) => b.vars.insert(key, value),
                    None => {
                        b.vars.remove(&key);
                    }
                }
            }
        } else {
            if surface != other_surface {
                b.choose(test);
                return Err("conditional state change".into());
            }
            (scope.offsets, scope.paths) = join_stacks(&b.shared, test, stack, other).inspect_err(|_| b.choose(test))?;
            b.surface = surface;
            scope.buffer = join_buffers(&b.shared, test, buffer, other_buffer).inspect_err(|_| b.choose(test))?;
            b.vars.join_branches(&b.shared, test, changes, other_changes).inspect_err(|_| b.choose(test))?;
        }
        if let Some(gone) = either(&b.shared, dead.clone(), back.clone())? {
            b.guard = guard(&b.shared, &parent, &negated(&gone))?;
        }
        Ok(Exit { next: Next::Run, dead, back })
    }
}
