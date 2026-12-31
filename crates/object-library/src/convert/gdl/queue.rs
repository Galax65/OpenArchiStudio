//! The parameter buffer: what PUT leaves for GET. An input may choose how many values are left, as an outline with or without a
//! bevel, and then each count they come to is kept apart until it is read.
use super::flow::{guard, negated};
use super::*;
use std::collections::VecDeque;
use std::rc::Rc;

/// Up to eight distinct counts. Long numeric lists do not get a larger byte allowance.
const WAYS: usize = 8;
pub(super) const MAX_VALUES: usize = source::MAX_ARRAY_CELLS;
pub(super) const MAX_BYTES: usize = 4 << 20;

pub(super) fn bytes(values: &[String]) -> usize {
    values.iter().map(|s| size_of::<String>() + s.capacity()).sum()
}

/// A snapshot shares PUT batches and their directory. A GET advances the cursor, retaining
/// only the first partly used batch. Writes in one arm never change another's snapshot.
#[derive(Clone, Default)]
struct Values {
    batches: Rc<VecDeque<Rc<[String]>>>,
    first: usize,
    len: usize,
    resident: usize,
}

impl PartialEq for Values {
    fn eq(&self, other: &Self) -> bool {
        self.shared(other) || self.len == other.len && self.iter().eq(other.iter())
    }
}

impl Values {
    fn shared(&self, other: &Self) -> bool {
        (self.len == 0 && other.len == 0) || (self.first == other.first && Rc::ptr_eq(&self.batches, &other.batches))
    }

    fn iter(&self) -> impl Iterator<Item = &String> {
        self.batches.iter().enumerate().flat_map(|(i, part)| part[if i == 0 { self.first } else { 0 }..].iter())
    }

    fn edit(&mut self, b: &mut Builder) -> Result<&mut VecDeque<Rc<[String]>>> {
        if Rc::strong_count(&self.batches) > 1 {
            b.steps += self.batches.len() / 32;
            b.step()?;
        }
        Ok(Rc::make_mut(&mut self.batches))
    }

    fn push(&mut self, b: &mut Builder, values: Vec<String>) -> Result<()> {
        if values.is_empty() {
            return Ok(());
        }
        let cost = bytes(&values) + size_of::<Rc<[String]>>() + 2 * size_of::<usize>();
        if values.len() > MAX_VALUES - self.len || cost > MAX_BYTES - self.resident {
            return Err("parameter buffer limit".into());
        }
        b.steps += cost / 256;
        b.step()?;
        let n = values.len();
        self.edit(b)?.push_back(values.into());
        self.len += n;
        self.resident += cost;
        Ok(())
    }

    fn advance(&mut self, b: &mut Builder, n: usize) -> Result<()> {
        let mut start = self.first + n;
        while self.batches.front().is_some_and(|part| start >= part.len()) {
            let part = self.edit(b)?.pop_front().ok_or("parameter buffer")?;
            self.resident -= bytes(&part) + size_of::<Rc<[String]>>() + 2 * size_of::<usize>();
            start -= part.len();
        }
        self.first = start;
        self.len -= n;
        Ok(())
    }

    fn either(b: &mut Builder, test: &str, yes: Self, no: Self) -> Result<Self> {
        if yes.shared(&no) {
            return Ok(yes);
        }
        if yes.len != no.len {
            return Err("unequal parameter buffer counts".into());
        }
        b.steps += yes.len;
        b.step()?;
        let mut words = Vec::with_capacity(yes.len);
        let mut budget = MAX_BYTES;
        for (a, c) in yes.iter().zip(no.iter()) {
            let value = if a == c { a.clone() } else { b.shared.keep(format!("if({test},{a},{c})"))? };
            budget = budget.checked_sub(size_of::<String>() + value.capacity()).ok_or("parameter buffer limit")?;
            words.push(value);
        }
        let mut out = Self::default();
        out.push(b, words)?;
        Ok(out)
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Buffer {
    now: Values,
    /// Where the inputs decide: the values, each under its test. One of the tests always holds.
    ways: Vec<(String, Values)>,
}

/// A repeated decision (including one in a loop) cannot change its answer on the same path.
fn opposed(a: &str, b: &str) -> bool {
    fn negates(a: &str, b: &str) -> bool {
        a.strip_prefix("not(").and_then(|s| s.strip_suffix(')')) == Some(b)
    }
    negates(a, b) || negates(b, a)
}

/// An enclosing branch can add more terms before the repeated test. Inspect only
/// conjunctions and shared aliases, never assume independent comparisons are opposites.
fn excluded(shared: &Shared, guard: &str, test: &str, budget: &mut usize) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    if opposed(guard, test) {
        return true;
    }
    if let Some(inner) = guard.strip_prefix("and(").and_then(|s| s.strip_suffix(')')) {
        return arguments(inner).is_ok_and(|parts| parts.into_iter().any(|part| excluded(shared, part, test, budget)));
    }
    if let Some(i) = guard.strip_prefix("Value_").and_then(|i| i.parse::<usize>().ok()).and_then(|i| i.checked_sub(1))
        && let Some((_, formula)) = shared.list.borrow().get(i)
    {
        return excluded(shared, formula, test, budget);
    }
    false
}

fn possible(shared: &Shared, guard: &Option<String>, test: &str) -> bool {
    !guard.as_deref().is_some_and(|p| excluded(shared, p, test, &mut 32))
        && cases::settled(shared, guard, test) != Some(0.)
        && !cases::excluded_by_choices(shared, guard, test)
}

impl Buffer {
    pub(super) fn put(&mut self, b: &mut Builder, values: Vec<String>) -> Result<()> {
        self.now.push(b, values)
    }

    pub(super) fn read(&mut self, b: &mut Builder, n: usize, take: bool, out: &mut Vec<String>) -> Result<()> {
        if n > self.now.len || n > MAX_VALUES.saturating_sub(out.len()) {
            return Err("invalid parameter buffer count".into());
        }
        b.steps += n;
        b.step()?;
        out.extend(self.now.iter().take(n).cloned());
        if take {
            self.now.advance(b, n)?;
            b.vars.insert("nsp".into(), self.now.len.to_string());
        }
        Ok(())
    }

    /// Scripts can write NSP, so check the current slot even when the
    /// queue is empty. Most statements need neither a new key nor a value.
    pub(super) fn sync_count(&self, b: &mut Builder) -> Result<()> {
        if self.now.len == 0 && self.ways.is_empty() && b.vars.get("nsp").is_some_and(|s| s == "0") {
            return Ok(());
        }
        b.vars.insert("nsp".into(), self.count(&b.shared, &b.guard)?);
        Ok(())
    }

    /// How many values are left, as a formula.
    pub(super) fn count(&self, shared: &Shared, guard: &Option<String>) -> Result<String> {
        // NSP is also read without GET or USE. A guard may already have
        // selected one length before the statement takes anything out.
        let mut ways = self.ways.iter().rev().filter(|(test, _)| guard.is_none() || possible(shared, guard, test));
        let Some((_, last)) = ways.next() else { return Ok(self.now.len.to_string()) };
        ways.try_fold(last.len.to_string(), |rest, (test, own)| shared.keep(format!("if({test},{},{rest})", own.len)))
    }

    /// FOR takes its upper bound once. Keep each initial queue with its own
    /// number of records, even when that bound was saved in a variable. Only
    /// the current count or its exact quotient by a record size qualifies.
    pub(super) fn records(&self, b: &Builder, last: &str) -> Option<Vec<(String, Self, usize)>> {
        if self.ways.is_empty() {
            return None;
        }
        let count = b.vars.get("nsp")?;
        let width = if last == count {
            1
        } else {
            let names = b.shared.list.borrow();
            let formula = last
                .strip_prefix("Value_")
                .and_then(|i| i.parse::<usize>().ok()?.checked_sub(1))
                .and_then(|i| names.get(i))
                .filter(|(name, _)| name == last)
                .map_or(last, |(_, formula)| formula.as_str());
            let (own, "/", width) = algebra::sides(formula)? else { return None };
            if own != count {
                return None;
            }
            width.parse::<usize>().ok().filter(|n| *n > 0)?
        };
        let mut runs = Vec::new();
        for (test, values) in &self.ways {
            if b.guard.is_some() && !possible(&b.shared, &b.guard, test) {
                continue;
            }
            if !values.len.is_multiple_of(width) {
                return None;
            }
            runs.push((test.clone(), Self { now: values.clone(), ways: Vec::new() }, values.len / width));
        }
        (runs.len() > 1).then_some(runs)
    }

    /// What is left after either arm of `test`.
    pub(super) fn join(b: &mut Builder, test: &str, yes: Self, no: Self) -> Result<Self> {
        if yes.ways.is_empty() && no.ways.is_empty() && yes.now.len == no.now.len {
            return Ok(Self { now: Values::either(b, test, yes.now, no.now)?, ways: Vec::new() });
        }
        if yes.ways.len() == no.ways.len()
            && !yes.ways.is_empty()
            && yes.ways.iter().zip(&no.ways).all(|((x, a), (y, c))| x == y && a.shared(c))
        {
            return Ok(yes);
        }
        let mut ways: Vec<(String, Values)> = Vec::new();
        for (test, arm) in [(test.to_owned(), yes), (negated(test), no)] {
            let inner = if arm.ways.is_empty() { vec![(test.clone(), arm.now)] } else { arm.ways };
            for (own, values) in inner {
                if opposed(&test, &own) {
                    continue;
                }
                let both = if own == test { own } else { b.shared.keep(format!("if({test},{own},0)"))? };
                match ways.iter().position(|(_, known)| known.len == values.len) {
                    Some(i) => {
                        let (known, before) = std::mem::take(&mut ways[i]);
                        ways[i] = (b.shared.keep(format!("or({both},{known})"))?, Values::either(b, &both, values, before)?);
                    }
                    None if ways.len() == WAYS => return Err("conditional buffer limit".into()),
                    None => ways.push((both, values)),
                }
            }
        }
        if ways.iter().map(|(_, values)| values.resident).sum::<usize>() > 2 * MAX_BYTES {
            return Err("conditional buffer limit".into());
        }
        match ways.len() {
            1 => Ok(Self { now: ways.remove(0).1, ways }),
            2..=WAYS => Ok(Self { now: Values::default(), ways }),
            _ => Err("conditional buffer limit".into()),
        }
    }
}

/// Whether a statement puts values in the buffer or takes them out.
fn uses(code: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '~' | '.');
    code.split(|c| !word(c)).any(|name| ["put", "get", "use"].iter().any(|known| name.eq_ignore_ascii_case(known)))
}

impl Context<'_> {
    /// Run a statement for each count of values the buffer may hold, then join what each left.
    pub(super) fn each_way<'a>(
        &mut self,
        b: &mut Builder,
        scope: &mut flow::Scope<'a>,
        code: &str,
        mut run: impl FnMut(&mut Self, &mut Builder, &mut flow::Scope<'a>) -> Result<()>,
    ) -> Result<()> {
        if scope.buffer.ways.is_empty() || !uses(code) {
            return self.each_path(b, scope, run);
        }
        let parent = b.guard.clone();
        let mut ways = std::mem::take(&mut scope.buffer.ways);
        // The tests round this statement may rule some of them out.
        ways.retain(|(test, _)| possible(&b.shared, &parent, test));
        let only = ways.len() == 1;
        let before = scope.place(b);
        let (mut changes, mut left) = (Vec::new(), Vec::new());
        for (test, values) in ways {
            b.vars.open_branch();
            b.guard = guard(&b.shared, &parent, &test)?;
            b.vars.insert("nsp".into(), values.len.to_string());
            scope.buffer.now = values;
            self.each_path(b, scope, &mut run).inspect_err(|_| {
                // With the inputs held another count may be the one there is.
                if !only {
                    b.choose(&test);
                }
            })?;
            if !only && scope.place(b) != before {
                b.choose(&test);
                return Err("conditional state change".into());
            }
            changes.push((test.clone(), b.vars.finish_branch()?));
            left.push((test, std::mem::take(&mut scope.buffer.now)));
        }
        b.guard = parent;
        let (_, mut joined) = changes.pop().ok_or("parameter buffer")?;
        for (test, own) in changes.into_iter().rev() {
            b.vars.open_branch();
            b.vars.join_branches(&b.shared, &test, own, joined).inspect_err(|_| b.choose(&test))?;
            joined = b.vars.finish_branch()?;
        }
        b.vars.apply(joined);
        let (_, last) = left.pop().ok_or("parameter buffer")?;
        let mut rest = Buffer { now: last, ways: Vec::new() };
        for (test, values) in left.into_iter().rev() {
            rest = Buffer::join(b, &test, Buffer { now: values, ways: Vec::new() }, rest)?;
        }
        scope.buffer = rest;
        Ok(())
    }
}
