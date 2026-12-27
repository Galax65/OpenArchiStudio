//! Read FOR headers once per script. Resolve their operands in each
//! invocation, never in the definition cache. The normal control-flow
//! interpreter and the deferred scalar operation use the same header.
use super::*;

pub(super) struct Header {
    pub variable: String,
    pub start: String,
    pub stop: String,
    pub step: String,
}

impl Header {
    pub fn parse(line: &str) -> Result<Self> {
        let header = line[3..].to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        let (variable, bounds) = header.split_once('=').ok_or("FOR assignment")?;
        let (start, stop) = bounds.split_once(" to ").ok_or("FOR range")?;
        let (stop, step) = stop.split_once(" step ").unwrap_or((stop, "1"));
        Ok(Self { variable: variable.trim().into(), start: start.trim().into(), stop: stop.trim().into(), step: step.trim().into() })
    }
}

struct Update<'a> {
    target: &'a str,
    yes: &'a str,
    branch: Option<(&'a str, Option<&'a str>)>,
}

fn assignment(line: &str) -> Option<(&str, &str)> {
    let (left, right) = line.split_once('=')?;
    let name = left.trim();
    expr::identifier(name).then_some((name, right.trim()))
}

impl<'a> Update<'a> {
    fn parse(body: &'a Lines) -> Option<Self> {
        match body {
            [(_, line)] => {
                let (target, yes) = assignment(line)?;
                Some(Self { target, yes, branch: None })
            }
            [(_, head), (_, line), rest @ ..] if op(head) == "if" => {
                let header = head[2..].trim();
                let pos = header.len().checked_sub(4)?;
                if !header.get(pos..)?.eq_ignore_ascii_case("then") {
                    return None;
                }
                let (target, yes) = assignment(line)?;
                let no = match rest {
                    [(_, end)] if end.eq_ignore_ascii_case("endif") => None,
                    [(_, alt), (_, other), (_, end)] if alt.eq_ignore_ascii_case("else") && end.eq_ignore_ascii_case("endif") => {
                        let (name, no) = assignment(other)?;
                        if !target.eq_ignore_ascii_case(name) {
                            return None;
                        }
                        Some(no)
                    }
                    _ => return None,
                };
                Some(Self { target, yes, branch: Some((header[..pos].trim(), no)) })
            }
            _ => None,
        }
    }
}

fn local(vars: &Variables, name: &str) -> bool {
    expr::identifier(name)
        && !vars.known.contains(name)
        && !matches!(name, "a" | "b" | "zzyzx" | "ntr" | "nsp" | "pi" | "true" | "false")
        && !["glob_", "wall_", "wido_", "symb_", "ac_", "roof_", "slab_", "shell_"].iter().any(|prefix| name.starts_with(prefix))
        && FIELDS[1..].iter().all(|prefix| tagged(vars, prefix, name).is_none())
}

/// A single scalar slot and a counter have local scope in the step.
/// Reuse the expression parser on isolated bindings. No helper local
/// containing a slot can escape into the surrounding program.
fn scalar(b: &Builder, source: &str, counter: &str, index: &str, target: &str) -> Option<String> {
    if source.len() > 900 || !source.bytes().all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || b"_().+-*/<>=#".contains(&c)) {
        return None;
    }
    let mut tmp = Builder::new();
    for token in words(source) {
        let name = token.to_ascii_lowercase();
        let value = match name.as_str() {
            "and" | "or" | "not" | "pi" | "true" | "false" => continue,
            "nsp" | "ntr" | "get" | "put" | "use" => return None,
            key if key == counter => index.to_owned(),
            key if key == target => "carry()".to_owned(),
            key => {
                if !expr::identifier(key) || FIELDS[1..].iter().any(|prefix| tagged(&b.vars, prefix, key).is_some()) {
                    return None;
                }
                b.vars.get(key)?.clone()
            }
        };
        tmp.vars.insert(name, value);
    }
    let result = expr(&tmp, source).ok()?;
    (tmp.unset.borrow().is_empty() && tmp.shared.list.borrow().is_empty()).then_some(result)
}

/// FOR visits both endpoints when the stride lands on the end. NEXT
/// leaves the counter at the first failing value, even on an empty
/// range. Restrict this shortcut to exact integer additions.
struct Range {
    count: String,
    index: String,
    after: String,
}

impl Range {
    fn new((first, last, step): (&str, &str, f64)) -> Option<Self> {
        let start = numeric(first)?;
        if start.fract() != 0. || step == 0. || step.fract() != 0. || step.abs() > i32::MAX as f64 {
            return None;
        }
        let count = if start == 1. && step == 1. {
            format!("max(0,rounddown({last}))")
        } else {
            format!("max(0,rounddown((({last})-({start}))/({step}))+1)")
        };
        let index = if start == 1. && step == 1. { "iteration()".to_owned() } else { format!("(({start})+(iteration()-1)*({step}))") };
        let after = limited(format!("({start})+({count})*({step})")).ok()?;
        Some(Self { count, index, after })
    }
}

/// Lower only a proven pure recurrence. The normal interpreter keeps
/// control over assignments affecting the range and over side effects.
fn lower(
    b: &Builder,
    body: &Lines,
    parameters: &[String],
    counter: &str,
    bound: &str,
    range: (&str, &str, f64),
) -> Option<(String, String, String)> {
    if !local(&b.vars, counter) || !b.shared.on || b.guard.is_some() || !b.shared.answers.is_empty() || b.in_pass {
        return None;
    }
    let update = Update::parse(body)?;
    let target = update.target.to_ascii_lowercase();
    if target == counter
        || parameters.iter().any(|name| name == counter || name == &target)
        || !local(&b.vars, &target)
        || words(bound).any(|s| s.eq_ignore_ascii_case(counter) || s.eq_ignore_ascii_case(&target))
    {
        return None;
    }
    let seed = b.vars.get(&target)?;
    let Range { count, index, after } = Range::new(range)?;
    let read = |s| scalar(b, s, counter, &index, &target);
    let yes = read(update.yes)?;
    let step = if let Some((test, no)) = update.branch {
        let condition = read(test)?;
        let other = match no {
            Some(s) => read(s)?,
            None => "carry()".into(),
        };
        format!("if({condition},{yes},{other})")
    } else {
        yes
    };
    if !step.contains("carry()") {
        return None;
    }
    let formula = limited(format!("fold({count},{seed},{step})")).ok()?;
    Some((target, formula, after))
}

pub(super) fn accumulate(
    b: &mut Builder,
    body: &Lines,
    parameters: &[String],
    counter: &str,
    bound: &str,
    range: (&str, &str, f64),
) -> Result<bool> {
    let Some((target, formula, after)) = lower(b, body, parameters, counter, bound, range) else { return Ok(false) };
    for _ in body {
        b.step()?;
    }
    let value = b.shared.named(formula, 0)?;
    b.vars.insert(target, value);
    b.vars.insert(counter.to_owned(), after);
    Ok(true)
}
