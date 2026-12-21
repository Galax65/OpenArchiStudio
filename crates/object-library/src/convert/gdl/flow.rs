//! Bounded control flow. Static labels belong to one script section.
use super::*;
use expr::{expr, key, limited};

type Lines = [(usize, String)];
type Stack = Vec<Frame>;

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

fn guard(parent: &Option<String>, cond: &str) -> Result<Option<String>> {
    limited(match parent {
        Some(p) => format!("and({p},{cond})"),
        None => cond.into(),
    })
    .map(Some)
}

pub(super) struct Scope<'a> {
    pub(super) entry: &'a Entry,
    pub(super) in_master: bool,
    pub(super) role: &'a str,
    pub(super) offsets: Stack,
    pub(super) inherited_cuts: usize,
    pub(super) parameters: Vec<String>,
    pub(super) returned: Vec<Binding>,
    pub(super) buffer: std::collections::VecDeque<String>,
    groups: BTreeMap<String, Vec<Value>>,
    grouping: bool,
    returning: bool,
    labels: BTreeMap<String, usize>,
    lines: std::sync::Arc<Lines>,
}

impl<'a> Scope<'a> {
    pub(super) fn new(entry: &'a Entry, role: &'a str, origin: Frame) -> Self {
        Self {
            entry,
            role,
            offsets: vec![origin],
            inherited_cuts: 0,
            in_master: false,
            parameters: Vec::new(),
            returned: Vec::new(),
            buffer: Default::default(),
            groups: BTreeMap::new(),
            grouping: false,
            returning: false,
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
                    Some(test) => guard(&outer, test)?,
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

    fn join_branches(&mut self, test: &str, yes: Changes, no: Changes) -> Result<()> {
        for key in yes.keys().chain(no.keys()).collect::<BTreeSet<_>>() {
            let before = self.get(key);
            let positive = yes.get(key).map_or(before, Option::as_ref);
            let negative = no.get(key).map_or(before, Option::as_ref);
            match (positive, negative) {
                (Some(a), Some(b)) if a == b => self.insert(key.clone(), a.clone()),
                (Some(_), Some(_)) if key.starts_with("array:") || key.starts_with("string:") => {
                    return Err("conditional text or array declaration".into());
                }
                (Some(a), Some(b)) => self.insert(key.clone(), limited(format!("if({test},{a},{b})"))?),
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
        let old_guard = b.guard.clone();
        let result = self.block(b, scope, &lines, 0, &mut n);
        b.guard = old_guard;
        result.map_err(|e| format!("{section}:{n} {e}"))?;
        if scope.returning {
            return Err(format!("{section}:{n} RETURN without GOSUB"));
        }
        Ok(())
    }

    fn block(&mut self, b: &mut Builder, scope: &mut Scope<'_>, mut lines: &Lines, depth: u8, n: &mut usize) -> Result<bool> {
        if depth > 16 {
            return Err("control nesting limit".into());
        }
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
                    scope.returning = true;
                    return Ok(true);
                }
                "gosub" | "goto" => {
                    let raw = code[name.len()..].trim();
                    let target = match label(raw) {
                        Ok(name) => name,
                        Err(_) => label(&expr::rhs(b, raw)?).map_err(|_| "dynamic script label")?,
                    };
                    let pos = *scope.labels.get(&target).ok_or("missing script label")?;
                    let source = scope.lines.clone();
                    // An explicit jump to an end-of-section label has no
                    // following statements and ends that section.
                    if pos == source.len() {
                        return Ok(true);
                    }
                    let stopped = self.block(b, scope, &source[pos..], depth + 1, n)?;
                    if name == "goto" {
                        return Ok(stopped);
                    }
                    if !scope.returning {
                        if stopped {
                            return Ok(true);
                        }
                        return Err("subroutine lacks RETURN".into());
                    }
                    scope.returning = false;
                }
                "end" | "exit" => {
                    scope.returned.clear();
                    for arg in arguments(code[name.len()..].trim())? {
                        if arg.split_once('(').is_some_and(|(op, _)| matches!(op.trim().to_ascii_lowercase().as_str(), "get" | "use")) {
                            scope.returned.extend(operands(b, arg, &mut scope.buffer)?.into_iter().map(Binding::Number));
                        } else {
                            scope.returned.push(Binding::read(b, arg)?);
                        }
                        if scope.returned.len() > 4096 {
                            return Err("macro return limit".into());
                        }
                    }
                    return Ok(true);
                }
                "if" => {
                    let (i, alt) = end(rest, "if")?;
                    let yes = &rest[..alt.unwrap_or(i)];
                    let no = alt.map_or(&rest[..0], |a| &rest[a + 1..i]);
                    let condition = code[2..].trim();
                    if !condition.to_ascii_lowercase().ends_with("then") {
                        return Err("expected THEN".into());
                    }
                    let test = expr(b, &condition[..condition.len() - 4])?;
                    if let Ok(value) = number(&test) {
                        if self.block(b, scope, if value == 0. { no } else { yes }, depth + 1, n)? {
                            return Ok(true);
                        }
                    } else {
                        if let [(_, last)] = yes
                            && last.eq_ignore_ascii_case("end")
                            && no.is_empty()
                        {
                            b.guard = guard(&b.guard, &format!("not({test})"))?;
                            lines = &rest[i + 1..];
                            continue;
                        }
                        b.vars.branches.push(Changes::new());
                        let stack = scope.offsets.clone();
                        let queue = scope.buffer.clone();
                        let surface = b.surface.clone();
                        let parent = b.guard.clone();
                        b.guard = guard(&parent, &test)?;
                        let stop = self.block(b, scope, yes, depth + 1, n)?;
                        if stop
                            && depth == 0
                            && !scope.in_master
                            && no.is_empty()
                            && !scope.returning
                            && scope.returned.is_empty()
                            && yes.last().is_some_and(|(_, cmd)| cmd.eq_ignore_ascii_case("end"))
                            && !rest[i + 1..]
                                .iter()
                                .any(|(_, cmd)| matches!(op(cmd).as_str(), "end" | "exit") && cmd.split_whitespace().count() > 1)
                        {
                            // The draft/detail branch has drawn its own view
                            // and ended. Only its geometry is visible outside.
                            // The other path continues with the incoming state.
                            b.vars.finish_branch()?;
                            scope.offsets = stack;
                            scope.buffer = queue;
                            b.surface = surface;
                            b.guard = guard(&parent, &format!("not({test})"))?;
                            lines = &rest[i + 1..];
                            continue;
                        }
                        if stop || surface != b.surface {
                            return Err("conditional state change".into());
                        }
                        let yes_stack = std::mem::replace(&mut scope.offsets, stack);
                        let yes_queue = std::mem::replace(&mut scope.buffer, queue);
                        let positive = b.vars.finish_branch()?;
                        b.vars.branches.push(Changes::new());
                        b.guard = guard(&parent, &format!("not({test})"))?;
                        if self.block(b, scope, no, depth + 1, n)?
                            || yes_stack.len() != scope.offsets.len()
                            || yes_stack.iter().zip(&scope.offsets).any(|(a, b)| a.axes != b.axes || a.rotations != b.rotations)
                            || surface != b.surface
                            || scope.buffer.len() != yes_queue.len()
                        {
                            return Err("conditional state change".into());
                        }
                        b.guard = parent;
                        for (a, v) in yes_stack
                            .iter()
                            .flat_map(|f| &f.at)
                            .zip(scope.offsets.iter_mut().flat_map(|f| &mut f.at))
                            .chain(yes_queue.iter().zip(scope.buffer.iter_mut()))
                        {
                            if a != v {
                                *v = limited(format!("if({test},{a},{v})"))?;
                            }
                        }
                        let negative = b.vars.finish_branch()?;
                        b.vars.join_branches(&test, positive, negative)?;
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
                    let num = |s: &str| expr(b, s)?.parse::<i32>().map_err(|_| "dynamic loop bound".to_string());
                    let (mut current, stop, step) = (num(start)?, num(stop)?, num(step)?);
                    if step == 0 {
                        return Err("zero loop step".into());
                    }
                    while if step > 0 { current <= stop } else { current >= stop } {
                        b.step()?;
                        b.vars.insert(var.clone(), current.to_string());
                        if self.block(b, scope, &rest[..i], depth + 1, n)? {
                            return Ok(true);
                        }
                        current = b.vars.get(&var).and_then(|v| v.parse().ok()).ok_or("dynamic loop counter")?;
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
                    if result? || !cuts.is_empty() {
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
                "placegroup" => scope.place_group(b, code[name.len()..].trim())?,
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
                                expr(b, dim)?
                                    .parse::<usize>()
                                    .ok()
                                    .filter(|n| (1..=65536).contains(n))
                                    .ok_or("unsupported array dimensions")?
                            };
                            sizes.push(len.to_string());
                            if sizes.len() > 2 {
                                return Err("unsupported array dimensions".into());
                            }
                        }
                        b.vars.insert(format!("array:{k}"), sizes.join(","));
                    }
                }
                _ => self.statement(b, scope, code)?,
            }
        }
        Ok(false)
    }
}
